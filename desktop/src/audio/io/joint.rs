// SPDX-License-Identifier: GPL-3.0-or-later
//! Several sound cards as one device, with the channels of all of them side by
//! side.
//!
//! Every card has a clock of its own, and no two of them agree. One gives the
//! clock of the set. The others are followed: `line` finds out how far apart
//! the clocks are, and `tape` reads what has to be played or was heard a very
//! little faster or slower. `deck` has what the callbacks do.
//!
//! A card that goes away is looked for every few seconds. The others play on
//! meanwhile, and its own channels are silent. If it was the one with the
//! clock, another one gives it until it is back.
use crate::lang::say;
use super::{
    rig::{Open, Parts, Shape, System, To},
    *,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
    time::Instant,
};

pub mod deck;
pub mod line;
pub mod tape;
#[cfg(test)]
pub mod tests;
use deck::{Core, Deck, Hears, Seat, Speaks};

/// Most devices in a set.
pub const MOST: usize = 6;
/// Seconds between looks whether a device has come back.
const RETRY: f64 = 2.;
/// A device whose callbacks do not come for so many seconds has stopped.
const STUCK: f64 = 3.;
/// A device that breaks so soon after it was opened is left alone for a while.
const SOON: f64 = 1.;

/// One device of a set, as the user has put it there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub device: String,
    /// Its channels in the set. None on a side that is not used.
    pub outs: u16,
    pub ins: u16,
    /// It gives the clock.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub clock: bool,
    /// Millionths of a second of a round trip that the device does not tell of,
    /// as a measurement has shown.
    #[serde(skip_serializing_if = "none")]
    pub extra: i64,
}
fn none(x: &i64) -> bool {
    *x == 0
}
/// Longest time that can be made up for, in millionths of a second.
pub const EXTRA: i64 = 500_000;

/// Drop what does not make sense, and have one clock among those that play.
pub fn sane(all: &mut Vec<Part>) {
    let mut room = [ports::MOST as u16; 2];
    let mut seen: Vec<String> = vec![];
    all.retain_mut(|p| {
        let fits = p.outs <= room[0] && p.ins <= room[1] && p.outs.max(p.ins) > 0;
        let good = fits && !p.device.is_empty() && !seen.contains(&p.device);
        if good && seen.len() < MOST {
            room = [room[0] - p.outs, room[1] - p.ins];
            seen.push(p.device.clone());
            p.extra = p.extra.clamp(-EXTRA, EXTRA);
            return true;
        }
        false
    });
    let at = all.iter().position(|p| p.clock && p.outs > 0);
    let at = at.or_else(|| all.iter().position(|p| p.outs > 0));
    for (i, p) in all.iter_mut().enumerate() {
        p.clock = Some(i) == at;
    }
}
pub fn is_sane(all: &[Part]) -> bool {
    let mut same = all.to_vec();
    sane(&mut same);
    same == all
}
/// Channels of all of them.
pub fn count(all: &[Part], input: bool) -> usize {
    let side = |p: &Part| usize::from(if input { p.ins } else { p.outs });
    all.iter().map(side).sum()
}
/// The device that has a channel of the set, and the number that it has there.
pub fn find(all: &[Part], input: bool, channel: usize) -> Option<(usize, usize)> {
    let mut first = 0;
    for (i, p) in all.iter().enumerate() {
        let own = usize::from(if input { p.ins } else { p.outs });
        if channel < first + own {
            return Some((i, channel - first));
        }
        first += own;
    }
    None
}

/// What a stream of one card has to do.
pub enum Work {
    Out(Speaks),
    In(Hears),
}
/// How one side of a card is to be opened.
pub struct Wish<'a> {
    pub device: &'a str,
    pub side: To,
    pub channels: usize,
    /// Zero for what the card likes best, beginning with that of the project.
    pub rate: u32,
    pub near: Rate,
    pub buffer: u32,
    /// Set by a stream that does not go on.
    pub broken: Box<dyn Fn() + Send + Sync>,
}
/// A way to open single cards. Tests have one without any.
pub trait Cards: Send {
    /// Open one side, with whatever `make` gives for the shape that it has.
    fn open(&mut self, wish: Wish, make: Box<dyn FnOnce(Shape) -> Work + Send>) -> Result<Card>;
    /// Whether it can be there at all. Asked before it is looked for, because
    /// that takes a while. None if only opening it can tell.
    fn there(&self, _device: &str) -> Option<bool> {
        None
    }
    /// Seconds on the clock that the callbacks are told the time from.
    fn now(&self) -> f64 {
        now()
    }
}
/// An open side of a card. It is closed when this is dropped.
pub struct Card {
    pub shape: Shape,
    pub _hold: Box<dyn Send>,
}

/// How one device of a set is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub device: String,
    /// It gives the clock now, and it was chosen to.
    pub leads: bool,
    pub chosen: bool,
    /// Why it is not there.
    pub lost: Option<String>,
    pub out: Option<Way>,
    pub inn: Option<Way>,
    /// Milliseconds that are made up for on top, as measured.
    pub extra: f64,
}
/// One side of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    pub rate: u32,
    /// Milliseconds that the device itself takes.
    pub late: f64,
    /// Milliseconds that it is off the clock now, and the most since it has
    /// settled.
    pub off: f64,
    pub worst: f64,
    /// Parts in a million that its clock is faster.
    pub drift: f64,
    pub dry: u32,
    pub moved: u32,
}

struct Member {
    part: Part,
    /// Outputs and inputs.
    cards: [Option<Card>; 2],
    /// Why it is not there, and when to look again. It stays so until the device
    /// runs, not only opens.
    lost: Option<(String, f64)>,
    opened: f64,
    /// Callbacks of both sides, and when there was a new one.
    seen: [(u64, f64); 2],
}
impl Member {
    fn is_open(&self) -> bool {
        self.cards.iter().any(Option::is_some)
    }
}
struct Set {
    cards: Box<dyn Cards>,
    all: Vec<Member>,
    deck: Option<Arc<Deck>>,
    health: Arc<rig::Health>,
    rate: u32,
    near: Rate,
    buffer: u32,
    news: VecDeque<String>,
    /// Frames made at some moment, to see that it goes on.
    last: (u64, f64),
}
fn locked(set: &Mutex<Set>) -> MutexGuard<'_, Set> {
    set.lock().unwrap_or_else(|e| e.into_inner())
}
/// Closes all of them.
struct Hold(Arc<Mutex<Set>>);
impl Drop for Hold {
    fn drop(&mut self) {
        let mut set = locked(&self.0);
        for m in &mut set.all {
            m.cards = [None, None];
        }
        // The halves go back to the rig with the core.
        set.deck = None;
    }
}

/// Seconds since some moment. Asked for once by every callback.
pub fn now() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

const SIDES: [To; 2] = [To::Out, To::In];
fn seat(side: To, n: usize) -> Seat {
    match side {
        To::Out => Seat::Out(n),
        To::In => Seat::In(n),
    }
}
impl Set {
    fn wants(&self, n: usize, side: To) -> usize {
        let p = &self.all[n].part;
        usize::from(match side {
            To::Out => p.outs,
            To::In => p.ins,
        })
    }
    fn open_side(&mut self, n: usize, side: To) -> Result<()> {
        let channels = self.wants(n, side);
        if channels == 0 || self.all[n].cards[side as usize].is_some() {
            return Ok(());
        }
        let deck = self.deck.clone().context("The set is closed")?;
        let seat = seat(side, n);
        // At the rate of the others if it can, since nothing is lost then.
        let common = deck.rate.load(Relaxed);
        let mut rates = vec![if common > 0 { common } else { self.rate }, 0];
        rates.dedup();
        let mut last = None;
        for rate in rates {
            let (d, b) = (deck.clone(), deck.clone());
            let wish = Wish {
                device: &self.all[n].part.device,
                side,
                channels,
                rate,
                near: self.near,
                buffer: self.buffer,
                broken: Box::new(move || b.side(seat).broken.store(true, Relaxed)),
            };
            let make = move |shape: Shape| match side {
                To::Out => Work::Out(Speaks::new(d, n, shape.channels, shape.rate)),
                To::In => Work::In(Hears::new(d, n, shape.channels, shape.rate)),
            };
            match self.cards.open(wish, Box::new(make)) {
                Ok(card) => {
                    self.all[n].cards[side as usize] = Some(card);
                    return Ok(());
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("The device does not open")))
    }
    fn open_member(&mut self, n: usize) -> Result<()> {
        for side in SIDES {
            if let Err(e) = self.open_side(n, side) {
                self.all[n].cards = [None, None];
                return Err(e);
            }
        }
        let now = self.cards.now();
        (self.all[n].seen, self.all[n].opened) = ([(0, now); 2], now);
        Ok(())
    }
    fn is_open(&self, n: usize, side: To) -> bool {
        self.all[n].cards[side as usize].is_some()
    }
    /// The best of those that are there: the chosen one, another that plays, or
    /// one that only listens. Whoever has just been opened comes last.
    fn leader(&self) -> Option<Seat> {
        let deck = self.deck.as_ref()?;
        let mut order: Vec<usize> = (0..self.all.len()).collect();
        order.sort_by_key(|n| !self.all[*n].part.clock);
        let of = |side: To| {
            let open = order.iter().filter(move |n| self.is_open(**n, side));
            open.map(move |n| seat(side, *n))
        };
        let all: Vec<Seat> = of(To::Out).chain(of(To::In)).collect();
        let runs = all.iter().find(|s| deck.side(**s).runs());
        runs.or(all.first()).copied()
    }
    /// Close a device that has broken, and open it again if it only ran dry.
    fn mend(&mut self, n: usize) {
        self.health.drop_out();
        self.all[n].cards = [None, None];
        for side in SIDES {
            if let Some(deck) = &self.deck {
                deck.side(seat(side, n)).broken.store(false, Relaxed);
            }
        }
        self.lead();
        let opened = match self.cards.now() - self.all[n].opened < SOON {
            true => Err(anyhow!("It stops again and again")),
            false => self.open_member(n),
        };
        if let Err(e) = opened {
            self.lose(n, &e);
        }
        self.lead();
    }
    fn lose(&mut self, n: usize, why: &anyhow::Error) {
        self.all[n].cards = [None, None];
        let again = self.cards.now() + RETRY;
        // Said once, however often it is looked for.
        if let Some(lost) = &mut self.all[n].lost {
            lost.1 = again;
            return;
        }
        let name = &self.all[n].part.device;
        self.news.push_back(told!(
            "{name} is not there: {why:#}   •   The other devices go on without it",
            name,
            why));
        self.all[n].lost = Some((format!("{why:#}"), again));
    }
    /// Have the right one lead.
    fn lead(&mut self) {
        let (Some(deck), Some(best)) = (&self.deck, self.leader()) else {
            return;
        };
        let now = deck.lead();
        let stays = now.is_some_and(|s| deck.side(s).open()) && !deck.started.load(Relaxed);
        if now != Some(best) && !stays {
            deck.choose(best);
        }
    }
    fn tick(&mut self) {
        let Some(deck) = self.deck.clone() else {
            return;
        };
        for n in 0..self.all.len() {
            let broken = |side: &To| {
                self.is_open(n, *side) && deck.side(seat(*side, n)).broken.swap(false, Relaxed)
            };
            if SIDES.iter().filter(|s| broken(s)).count() > 0 {
                self.mend(n);
            }
        }
        let now = self.cards.now();
        for n in 0..self.all.len() {
            if self.all[n].is_open() {
                self.watch(n, now, &deck);
            } else if self.all[n].lost.as_ref().is_none_or(|l| l.1 <= now) {
                let away = self.cards.there(&self.all[n].part.device) == Some(false);
                let opened = match away {
                    true => Err(anyhow!("No such device")),
                    false => self.open_member(n),
                };
                match opened {
                    Ok(()) => self.fits(n, &deck),
                    Err(e) => self.lose(n, &e),
                }
            }
        }
        self.lead();
        let made = deck.made.load(Relaxed);
        if made != self.last.0 {
            self.last = (made, now);
        }
        // Long enough for another one to have taken the lead.
        let stuck = now - self.last.1 > STUCK * 2.;
        if stuck || deck.short.swap(false, Relaxed) || self.leader().is_none() {
            self.last.1 = now;
            // All of them are opened again, with everybody who plays.
            self.health.stumble(To::Out);
        }
    }
    /// See whether an open device runs.
    fn watch(&mut self, n: usize, now: f64, deck: &Deck) {
        let mut runs = true;
        for (i, side) in SIDES.into_iter().enumerate() {
            if !self.is_open(n, side) {
                continue;
            }
            let side = deck.side(seat(side, n));
            let turns = side.turns.load(Relaxed);
            let seen = &mut self.all[n].seen[i];
            if turns != seen.0 {
                *seen = (turns, now);
            } else if now - seen.1 > STUCK {
                self.health.drop_out();
                return self.lose(n, &anyhow!("It does not run"));
            }
            runs &= side.runs();
        }
        if runs && self.all[n].lost.take().is_some() {
            let name = &self.all[n].part.device;
            self.news
                .push_back(told!("{name} is back and takes part again", name));
        }
    }
    /// An input that came back at another rate than it had cannot be read.
    fn fits(&self, n: usize, deck: &Deck) {
        let was = self.all[n].cards[1].as_ref().map(|c| c.shape.rate);
        if was.is_some_and(|r| r != deck.rate.load(Relaxed)) {
            deck.short.store(true, Relaxed);
        }
    }
    fn told(&self) -> Vec<Told> {
        let deck = self.deck.as_ref();
        let lead = deck.and_then(|d| d.lead());
        let one = |(n, m): (usize, &Member)| {
            let way = |side: To| {
                let s = deck?.side(seat(side, n));
                let rate = s.rate.load(Relaxed);
                (rate > 0).then(|| Way {
                    rate,
                    late: f64::from(s.late()) * 1e3 / f64::from(rate),
                    off: f64::from(s.off.load(Relaxed)) * 1e-6,
                    worst: f64::from(s.worst.load(Relaxed)) * 1e-6,
                    drift: f64::from(s.drift.load(Relaxed)) * 1e-3,
                    dry: s.dry.load(Relaxed),
                    moved: s.moved.load(Relaxed),
                })
            };
            Told {
                device: m.part.device.clone(),
                leads: lead == Some(Seat::Out(n)) || lead == Some(Seat::In(n)),
                chosen: m.part.clock,
                lost: m.lost.as_ref().map(|l| l.0.clone()),
                out: way(To::Out),
                inn: way(To::In),
                extra: m.part.extra as f64 * 1e-3,
            }
        };
        self.all.iter().enumerate().map(one).collect()
    }
}

/// The set as the rig sees it: one device.
pub struct Joint(Arc<Mutex<Set>>);
impl Joint {
    pub fn new(cards: Box<dyn Cards>) -> Self {
        Self(Arc::new(Mutex::new(Set {
            cards,
            all: vec![],
            deck: None,
            health: Default::default(),
            rate: 0,
            near: Rate::FILE,
            buffer: 0,
            news: Default::default(),
            last: (0, 0.),
        })))
    }
}
impl System for Joint {
    fn name(&self) -> String {
        say("the set of devices").into()
    }
    fn duplex(&self) -> bool {
        true
    }
    fn open(&mut self, config: &AudioConfig, _: To, parts: &mut Parts) -> Result<Open> {
        let mut list = config.parts.clone();
        sane(&mut list);
        ensure!(
            !list.is_empty(),
            "The set has no devices. Add some on the audio page"
        );
        let (outs, ins) = (count(&list, false), count(&list, true));
        ensure!(outs > 0, "No device of the set has outputs in use");
        let mut set = locked(&self.0);
        // At the highest rate and with the largest buffer this is still longer
        // than anybody is behind.
        let frames = 1usize << 16;
        let side = |channels: u16, extra: i64| {
            deck::Side::new(channels.into(), frames, extra as f64 * 1e-6)
        };
        let deck = Arc::new(Deck::new(
            list.iter().map(|p| side(p.outs, 0)).collect(),
            list.iter().map(|p| side(p.ins, p.extra)).collect(),
            parts.health.clone(),
        ));
        set.deck = Some(deck.clone());
        set.health = parts.health.clone();
        (set.rate, set.near, set.buffer) = (config.rate, config.near, config.buffer);
        set.news.clear();
        set.last = (0, set.cards.now());
        let member = |part| Member {
            part,
            cards: [None, None],
            lost: None,
            opened: 0.,
            seen: Default::default(),
        };
        set.all = list.into_iter().map(member).collect();
        // The one with the clock comes first, and with it the rate.
        let mut order: Vec<usize> = (0..set.all.len()).collect();
        order.sort_by_key(|n| !set.all[*n].part.clock);
        let mut gone = vec![];
        for n in order {
            if let Err(e) = set.open_member(n) {
                gone.push((n, e));
            }
        }
        let Some(lead) = set.leader() else {
            // Nobody plays without a device.
            (set.deck, set.all) = (None, vec![]);
            let why = gone.into_iter().next().map(|g| g.1);
            return Err(why.unwrap_or_else(|| anyhow!("No device of the set opens")));
        };
        gone.iter().for_each(|(n, e)| set.lose(*n, e));
        let block = match lead {
            Seat::Out(n) => set.all[n].cards[0].as_ref(),
            Seat::In(n) => set.all[n].cards[1].as_ref(),
        };
        let block = block.map_or(0, |c| c.shape.block);
        let rate = deck.rate.load(Relaxed);
        let outlet = parts.outlet(outs, rate, block, None);
        let intake = (ins > 0).then(|| parts.intake(ins, rate));
        deck.put(Box::new(Core::new(&deck, outlet, intake)));
        deck.choose(lead);
        let shape = |channels| Shape {
            channels,
            rate,
            block,
        };
        Ok(Open {
            output: Some(shape(outs)),
            input: (ins > 0).then(|| shape(ins)),
            _hold: Box::new(Hold(self.0.clone())),
        })
    }
    fn news(&mut self) -> Option<String> {
        let mut set = locked(&self.0);
        set.tick();
        set.news.pop_front()
    }
    fn loud(&self) -> bool {
        true
    }
    fn parts(&self) -> Vec<Told> {
        locked(&self.0).told()
    }
}
