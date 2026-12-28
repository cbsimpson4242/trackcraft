// SPDX-License-Identifier: GPL-3.0-or-later
//! One member of a shared session, without the network and without a clock of
//! its own: packets and moments are handed in, packets are handed out. The
//! packets themselves are described in `wire.rs`.
//!
//! Nobody leads. Every member keeps the distance from its steady clock to the
//! common one. It asks the others for theirs, trusts the answers that came
//! back quickest, and moves its own a part of the way to the middle of all.
//! So do the others, and what one of them does wrong the rest outvote. Who
//! comes later takes over the clock and the timeline that are there. When two
//! sessions meet, the older one stays.
use super::wire::{Bad, Body, Flags, Lead, Packet, Stamp, Timeline, Transport, BEAT, COUNTED};
use crate::session::tempo::Bpm;
use std::{
    collections::{BTreeMap, VecDeque},
    net::SocketAddr,
    ops::Range,
};

/// All times are in microseconds.
const SECOND: i64 = 1_000_000;
/// A member that nothing was heard of for this long is gone.
const SILENCE: i64 = 3 * SECOND;
/// One that did not answer for this long is not believed.
const TRUST: i64 = 5 * SECOND;
const HELLO: i64 = SECOND / 4;
/// Repeats of news, for what gets lost.
const REPEAT: i64 = SECOND / 50;
const REPEATS: u8 = 3;
/// Listening before a session is founded.
const LISTEN: i64 = 1_200_000;
const ASK: i64 = SECOND / 4;
const EAGER: i64 = SECOND / 12;
/// Questions a second to all others together, about.
const ASKS: i64 = 16;
const ENOUGH: usize = 4;
const SAMPLES: usize = 8;
/// A round trip that took longer says nothing about clocks.
const TRIP: i64 = SECOND / 2;
const NUDGE: i64 = SECOND / 2;
/// Sessions founded within this are as old as each other.
const TWINS: f64 = 2e6;
/// Members at most, and those remembered that have left.
pub(crate) const MOST: usize = 64;
const LEFT: usize = 256;
/// Nobody makes this many changes while someone listens.
const LEAP: u64 = 1_000_000;
/// Answers a second, and how many at once.
const ANSWERS: f64 = 300.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum To {
    All,
    One(SocketAddr),
}
/// What was not read, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ignored {
    pub garbage: u64,
    pub long: u64,
    pub version: u64,
    pub replayed: u64,
    /// Answers nobody asked for, floods, and members beyond the most.
    pub unasked: u64,
    /// The same packet over two ways at once. Nothing is wrong with that.
    pub doubled: u64,
}
impl Ignored {
    pub fn all(&self) -> u64 {
        self.garbage + self.long + self.version + self.replayed + self.unasked
    }
}

/// The sequences that have been seen of one member.
#[derive(Clone, Copy, Default)]
struct Window {
    top: u64,
    seen: u64,
}
impl Window {
    /// Whether this one is new. The last 64 may come in any order.
    fn admit(&mut self, n: u64) -> bool {
        if n > self.top {
            let by = n - self.top;
            self.seen = if by < 64 { self.seen << by } else { 0 } | 1;
            self.top = n;
            return true;
        }
        let back = self.top - n;
        let bit = 1u64.checked_shl(back as u32).filter(|_| back < 64);
        let new = bit.is_some_and(|b| self.seen & b == 0);
        self.seen |= bit.unwrap_or(0);
        new
    }
}
struct Sample {
    at: i64,
    /// From our own clock to the common one, as that member has it.
    offset: f64,
    trip: i64,
}
struct Peer {
    at: SocketAddr,
    session: u64,
    flags: Flags,
    said: Option<(Timeline, Transport, Lead)>,
    window: Window,
    heard: i64,
    answered: Option<i64>,
    ask: i64,
    samples: VecDeque<Sample>,
}
impl Peer {
    fn trusted(&self, now: i64) -> bool {
        self.answered.is_some_and(|t| now - t < TRUST)
    }
    /// The samples whose packets were least held up.
    fn best(&self) -> Vec<&Sample> {
        let mut all: Vec<_> = self.samples.iter().collect();
        all.sort_by_key(|s| s.trip);
        let least = all.first().map_or(0, |s| s.trip);
        let good = all
            .iter()
            .filter(|s| s.trip <= least + (least / 2).max(100));
        let n = good.count().max(3).min(all.len());
        all.truncate(n);
        all
    }
    /// The distance from our clock to its common one.
    fn offset(&self) -> Option<f64> {
        if self.samples.len() < ENOUGH {
            return None;
        }
        Some(middle(self.best().iter().map(|s| s.offset).collect()))
    }
    fn age(&self, now: i64) -> f64 {
        let all = self.samples.iter().map(|s| (now - s.at) as f64);
        all.sum::<f64>() / self.samples.len().max(1) as f64
    }
}
fn middle(mut all: Vec<f64>) -> f64 {
    all.sort_by(f64::total_cmp);
    match all.len() {
        0 => 0.,
        n => (all[(n - 1) / 2] + all[n / 2]) / 2.,
    }
}

struct Question {
    nonce: u64,
    member: u64,
    at: i64,
}

/// What is known of the session at some moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct View {
    /// Our own number, and that of the session. 0 while looking for one.
    pub me: u64,
    pub session: u64,
    /// Members that answer, with this one.
    pub members: usize,
    /// Those of them with a tempo map that play, without this one.
    pub others_mapped: usize,
    /// Microseconds from our clock to the common one.
    pub offset: f64,
    /// How far the others are from us, and how much that varies.
    pub apart: f64,
    pub jitter: f64,
    /// The quickest way there and back.
    pub trip: i64,
    pub timeline: Timeline,
    pub transport: Transport,
    pub lead: Lead,
    pub ignored: Ignored,
    /// Something was heard from somebody else, also if it does not answer.
    pub heard: bool,
}
impl View {
    pub fn joined(&self) -> bool {
        self.session != 0
    }
    /// Beats of the session at a moment of our own clock.
    pub fn beat(&self, at: f64) -> f64 {
        self.timeline.beat(at + self.offset)
    }
    /// The moment of a beat on our own clock.
    pub fn when(&self, beat: f64) -> f64 {
        self.timeline.when(beat) - self.offset
    }
    /// The member whose tempo map counts, if it is there and is not us.
    pub fn led(&self) -> bool {
        self.lead.member != 0 && self.lead.member != self.me
    }
    pub fn leads(&self) -> bool {
        self.lead.member == self.me && self.me != 0
    }
}

pub(crate) struct Member {
    id: u64,
    dice: u64,
    port: u16,
    ports: Range<u16>,
    session: u64,
    offset: f64,
    began: i64,
    flags: Flags,
    timeline: Timeline,
    transport: Transport,
    lead: Lead,
    peers: BTreeMap<u64, Peer>,
    /// Members that were here, and whether they said that they leave.
    left: VecDeque<(u64, Window, bool)>,
    questions: VecDeque<Question>,
    sequence: u64,
    hello: i64,
    repeats: u8,
    nudge: i64,
    /// Answers that may still be given.
    answers: (f64, i64),
    ignored: Ignored,
    heard: bool,
    /// When one of our own packets last came back over the network.
    pub echo: Option<i64>,
    pub out: Vec<(To, Vec<u8>)>,
}
impl Member {
    /// `seed` is any random number. `first` is the timeline if this one is the
    /// first member, with its moment on our own clock.
    pub fn new(now: i64, seed: u64, port: u16, ports: Range<u16>, first: Timeline) -> Self {
        let mut new = Self {
            id: 0,
            dice: seed,
            port,
            ports,
            session: 0,
            offset: 0.,
            began: now,
            flags: Flags::default(),
            timeline: first,
            transport: Transport::default(),
            lead: Lead::default(),
            peers: BTreeMap::new(),
            left: VecDeque::new(),
            questions: VecDeque::new(),
            sequence: 0,
            hello: now,
            repeats: 0,
            nudge: now,
            answers: (ANSWERS, now),
            ignored: Ignored::default(),
            heard: false,
            echo: None,
            out: vec![],
        };
        new.id = new.random();
        new
    }
    /// Numbers that do not repeat, from the seed.
    fn random(&mut self) -> u64 {
        self.dice = self.dice.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = self.dice;
        x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        (x ^ x >> 31).max(1)
    }
    fn say(&mut self, to: To, body: Body) {
        self.sequence += 1;
        let packet = Packet {
            member: self.id,
            session: self.session,
            sequence: self.sequence,
            port: self.port,
            flags: self.flags,
            body,
        };
        self.out.push((to, packet.write()));
    }
    fn news(&mut self, now: i64) {
        (self.hello, self.repeats) = (now, REPEATS);
    }
    fn common(&self, now: i64) -> i64 {
        (now as f64 + self.offset).round() as i64
    }

    /// Take in a packet that came at `at`. `now` is when it is answered.
    pub fn hear(&mut self, at: i64, now: i64, bytes: &[u8], from: SocketAddr) {
        let p = match Packet::read(bytes) {
            Ok(p) => p,
            Err(Bad::Garbage) => {
                self.ignored.garbage += 1;
                return;
            }
            Err(Bad::Long) => {
                self.ignored.long += 1;
                return;
            }
            Err(Bad::Version) => {
                self.ignored.version += 1;
                return;
            }
        };
        if p.member == self.id {
            // What we said to everyone comes back, also over the network if
            // it carries such packets at all.
            if !from.ip().is_loopback() {
                self.echo = Some(at);
            }
            return;
        }
        if !self.ports.contains(&p.port) {
            self.ignored.garbage += 1;
            return;
        }
        let from = SocketAddr::new(from.ip(), p.port);
        if !self.fresh(at, &p, from) {
            return;
        }
        self.heard = true;
        match p.body {
            Body::Bye => self.part(p.member, true),
            Body::Ask { nonce } => {
                let (left, since) = self.answers;
                let left = (left + (at - since).max(0) as f64 * ANSWERS / 1e6).min(ANSWERS);
                self.answers = (left, at.max(since));
                if left < 1. {
                    self.ignored.unasked += 1;
                    return;
                }
                self.answers.0 -= 1.;
                let (came, went) = (self.common(at), self.common(now.max(at)));
                self.say(To::One(from), Body::Answer { nonce, came, went });
            }
            Body::Hello(t, r, l) => {
                let Some(peer) = self.peers.get_mut(&p.member) else {
                    return;
                };
                if p.session != peer.session {
                    // Overtaken by a later one, from another session.
                    return;
                }
                (peer.flags, peer.said) = (p.flags, Some((t, r, l)));
                self.believe(p.member, at);
            }
            Body::Answer { nonce, came, went } => {
                let mine = |q: &Question| q.nonce == nonce && q.member == p.member;
                let Some(k) = self.questions.iter().position(mine) else {
                    self.ignored.unasked += 1;
                    return;
                };
                let sent = self.questions.remove(k).map_or(at, |q| q.at);
                let trip = at - sent - (went - came);
                let Some(peer) = self.peers.get_mut(&p.member) else {
                    return;
                };
                if !(0..=TRIP).contains(&trip) {
                    return;
                }
                peer.answered = Some(at);
                if p.session != 0 && p.session == peer.session {
                    let offset = ((came - sent) as f64 + (went - at) as f64) / 2.;
                    if peer.samples.len() == SAMPLES {
                        peer.samples.pop_front();
                    }
                    peer.samples.push_back(Sample { at, offset, trip });
                }
                self.believe(p.member, at);
                self.meet(at);
            }
        }
    }
    /// Look up who sent something. False if it is old.
    fn fresh(&mut self, now: i64, p: &Packet, from: SocketAddr) -> bool {
        if let Some(peer) = self.peers.get_mut(&p.member) {
            if !peer.window.admit(p.sequence) {
                let just = peer.window.top - p.sequence < 8 && now - peer.heard < SECOND / 5;
                if just {
                    self.ignored.doubled += 1;
                } else {
                    self.ignored.replayed += 1;
                }
                return false;
            }
            (peer.heard, peer.at) = (now, from);
            if peer.session != p.session && p.sequence == peer.window.top {
                // It keeps another clock from now on.
                peer.samples.clear();
                (peer.session, peer.said) = (p.session, None);
            }
            return true;
        }
        let mut window = Window::default();
        if let Some(k) = self.left.iter().position(|l| l.0 == p.member) {
            let (_, old, bye) = &mut self.left[k];
            if *bye || !old.admit(p.sequence) {
                self.ignored.replayed += 1;
                return false;
            }
            window = *old;
            self.left.remove(k);
        } else {
            window.admit(p.sequence);
        }
        if p.body == Body::Bye {
            return true;
        }
        if self.peers.len() >= MOST - 1 {
            self.ignored.unasked += 1;
            return false;
        }
        let peer = Peer {
            at: from,
            session: p.session,
            flags: p.flags,
            said: None,
            window,
            heard: now,
            answered: None,
            ask: now,
            samples: VecDeque::new(),
        };
        self.peers.insert(p.member, peer);
        // It should not have to wait until it hears of us.
        self.hello = self.hello.min(now + REPEAT);
        true
    }
    fn part(&mut self, member: u64, bye: bool) {
        let window = self.peers.remove(&member).map(|p| p.window);
        if self.left.len() == LEFT {
            self.left.pop_front();
        }
        self.left
            .push_back((member, window.unwrap_or_default(), bye));
        self.questions.retain(|q| q.member != member);
    }
    /// Take over what a member of the same session has said, where it is newer.
    fn believe(&mut self, member: u64, now: i64) {
        let Some(peer) = self.peers.get(&member) else {
            return;
        };
        if self.session == 0 || peer.session != self.session || !peer.trusted(now) {
            return;
        }
        let Some((t, r, l)) = peer.said else { return };
        let newer = |new: Stamp, old: Stamp| new > old && new.count - old.count <= LEAP;
        if newer(t.stamp, self.timeline.stamp) {
            self.timeline = t;
        }
        if newer(r.stamp, self.transport.stamp) {
            self.transport = r;
        }
        if newer(l.stamp, self.lead.stamp) {
            self.lead = l;
        }
    }

    /// Join a session, or change to an older one.
    fn meet(&mut self, now: i64) {
        // Its number, how much its clock is ahead of ours, and who is in it.
        let mut best: Option<(u64, f64)> = None;
        let older = |a: (u64, f64), b: (u64, f64)| {
            let ahead = a.1 - b.1;
            ahead > TWINS || (ahead.abs() <= TWINS && a.0 < b.0)
        };
        for p in self.peers.values() {
            if p.session == 0 || p.session == self.session || !p.trusted(now) || p.said.is_none() {
                continue;
            }
            let Some(offset) = p.offset() else { continue };
            if best.is_none_or(|b| older((p.session, offset), b)) {
                best = Some((p.session, offset));
            }
        }
        let Some(best) = best else { return };
        if self.session != 0 && !older(best, (self.session, self.offset)) {
            return;
        }
        let there = |p: &&Peer| p.session == best.0 && p.trusted(now);
        let all = self.peers.values().filter(there);
        self.offset = middle(all.clone().filter_map(Peer::offset).collect());
        self.session = best.0;
        let said = || all.clone().filter_map(|p| p.said);
        let time = said().map(|s| s.0).max_by_key(|t| t.stamp);
        let transport = said().map(|s| s.1).max_by_key(|r| r.stamp);
        let lead = said().map(|s| s.2).max_by_key(|l| l.stamp);
        self.timeline = time.unwrap_or(self.timeline);
        self.transport = transport.unwrap_or_default();
        self.lead = lead.unwrap_or_default();
        self.nudge = now + NUDGE;
        self.news(now);
    }

    /// Do what is due. Call it every ten milliseconds or so.
    pub fn tick(&mut self, now: i64) {
        let gone: Vec<u64> = self
            .peers
            .iter()
            .filter(|p| now - p.1.heard > SILENCE)
            .map(|p| *p.0)
            .collect();
        for member in gone {
            self.part(member, false);
        }
        self.questions.retain(|q| now - q.at <= TRIP);
        self.meet(now);
        if self.session == 0 {
            // Somebody who is still being asked may have one.
            let near = |p: &Peer| p.session != 0 && p.trusted(now);
            let near = self.peers.values().any(near);
            let wait = if near { LISTEN * 3 } else { LISTEN };
            if now - self.began >= wait {
                self.found(now);
            }
        } else if now >= self.nudge {
            self.nudge = now + NUDGE;
            self.agree(now);
        }
        let crowd = self.peers.len() as i64;
        let every = ASK.max(crowd * SECOND / ASKS);
        let mut ask = vec![];
        for (id, p) in &mut self.peers {
            if now >= p.ask {
                let eager = p.samples.len() < ENOUGH && (p.session != 0 || p.answered.is_none());
                p.ask = now + if eager { EAGER.max(every / 3) } else { every };
                ask.push((*id, p.at));
            }
        }
        for (member, at) in ask {
            let nonce = self.random();
            self.questions.push_back(Question {
                nonce,
                member,
                at: now,
            });
            self.say(To::One(at), Body::Ask { nonce });
        }
        if now >= self.hello {
            self.hello = now + if self.repeats > 0 { REPEAT } else { HELLO };
            self.repeats = self.repeats.saturating_sub(1);
            let body = Body::Hello(self.timeline, self.transport, self.lead);
            self.say(To::All, body);
        }
    }
    /// Nobody is there. The common clock starts here, and with it the age of
    /// the session.
    fn found(&mut self, now: i64) {
        self.session = self.random();
        let (from, first) = (-(now as f64), self.timeline);
        self.timeline = Timeline {
            stamp: Stamp {
                count: 1,
                by: self.id,
            },
            // The first timeline was given on our own clock.
            at: first.at.saturating_add(from as i64),
            ..first
        };
        self.offset = from;
        (self.transport, self.lead) = (Transport::default(), Lead::default());
        self.nudge = now + NUDGE;
        self.news(now);
    }
    /// How far the others of the session are from us.
    fn apart(&self, now: i64) -> impl Iterator<Item = (&Peer, f64)> {
        let here = move |p: &&Peer| p.session == self.session && p.trusted(now);
        let all = self.peers.values().filter(here);
        all.filter_map(|p| Some((p, p.offset()? - self.offset)))
    }
    fn agree(&mut self, now: i64) {
        let mut all: Vec<f64> = self.apart(now).map(|p| p.1).collect();
        if all.is_empty() {
            return;
        }
        // Answers are a little old. Going faster than they come swings.
        let ages: f64 = self.apart(now).map(|p| p.0.age(now)).sum();
        let age = (ages / all.len() as f64).max(1e6);
        all.push(0.);
        self.offset += middle(all) * 0.25 * 1e6 / age;
    }

    /// Say goodbye.
    pub fn leave(&mut self) {
        self.say(To::All, Body::Bye);
    }
    pub fn flags(&mut self, now: i64, flags: Flags) {
        if self.flags != flags {
            self.flags = flags;
            self.news(now);
        }
    }
    fn next(&self, old: Stamp) -> Stamp {
        Stamp {
            count: (old.count + 1).min(COUNTED),
            by: self.id,
        }
    }
    /// Another tempo from now on, for everyone. The beat goes on from where it
    /// is. False if nothing was changed.
    pub fn tempo(&mut self, now: i64, bpm: Bpm) -> bool {
        if self.session == 0 {
            let beat = self.timeline.beat(now as f64);
            (self.timeline.at, self.timeline.bpm) = (now, bpm);
            self.timeline.beat = (beat * BEAT as f64).round() as i64;
            return true;
        }
        if bpm == self.timeline.bpm || self.led(now) {
            return false;
        }
        let at = self.common(now);
        let beat = self.timeline.beat(at as f64);
        self.timeline = Timeline {
            stamp: self.next(self.timeline.stamp),
            bpm,
            at,
            beat: (beat * BEAT as f64).round() as i64,
            ..self.timeline
        };
        self.news(now);
        true
    }
    /// Give the whole timeline, as who leads does. `at` is on our own clock.
    pub fn publish(&mut self, now: i64, mut new: Timeline) {
        if self.session == 0 {
            self.timeline = new;
        } else if !self.led(now) {
            new.at = (new.at as f64 + self.offset).round() as i64;
            new.stamp = self.next(self.timeline.stamp);
            self.timeline = new;
            self.news(now);
        }
    }
    /// Start or stop everyone who has chosen to do so together.
    pub fn transport(&mut self, now: i64, playing: bool, beat: f64) {
        if self.session != 0 {
            self.transport = Transport {
                stamp: self.next(self.transport.stamp),
                playing,
                beat: (beat * BEAT as f64).round() as i64,
            };
            self.news(now);
        }
    }
    /// Lead with a tempo map, or let go. Whoever does so last leads.
    pub fn lead(&mut self, now: i64, on: bool) {
        let member = if on { self.id } else { 0 };
        let mine = self.lead.member == self.id;
        if self.session != 0 && on != mine {
            self.lead = Lead {
                stamp: self.next(self.lead.stamp),
                member,
            };
            self.news(now);
        }
    }
    /// Somebody else leads, and is there.
    fn led(&self, now: i64) -> bool {
        self.leader(now).is_some_and(|m| m != self.id)
    }
    fn leader(&self, now: i64) -> Option<u64> {
        let m = self.lead.member;
        let there = |p: &Peer| p.session == self.session && p.trusted(now);
        (m == self.id || self.peers.get(&m).is_some_and(there)).then_some(m)
    }

    pub fn view(&self, now: i64) -> View {
        let here: Vec<_> = self
            .peers
            .values()
            .filter(|p| self.session != 0 && p.session == self.session && p.trusted(now))
            .collect();
        let apart: Vec<f64> = self.apart(now).map(|p| p.1).collect();
        // How the single answers scatter around what is made of them.
        let mut off = vec![];
        for p in &here {
            if let Some(mid) = p.offset() {
                off.extend(p.best().iter().map(|s| (s.offset - mid).abs()));
            }
        }
        let trips = here.iter().flat_map(|p| p.samples.iter().map(|s| s.trip));
        let mapped = |p: &&&Peer| p.flags.mapped && p.flags.playing;
        View {
            me: self.id,
            session: self.session,
            members: here.len() + (self.session != 0) as usize,
            others_mapped: here.iter().filter(mapped).count(),
            offset: self.offset,
            apart: middle(apart),
            jitter: middle(off) * 1.48,
            trip: trips.min().unwrap_or(0),
            timeline: self.timeline,
            transport: self.transport,
            lead: Lead {
                member: self.leader(now).unwrap_or(0),
                ..self.lead
            },
            ignored: self.ignored,
            heard: self.heard,
        }
    }
}

#[cfg(test)]
#[path = "member_tests.rs"]
mod tests;
