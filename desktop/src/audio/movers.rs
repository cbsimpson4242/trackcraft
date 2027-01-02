// SPDX-License-Identifier: GPL-3.0-or-later
//! What plays the automation clips in the slots of tracks and buses.
//!
//! Every row with such a clip has a deck of its own for them, beside the one
//! that plays its music, so both are launched, looped, followed and stopped by
//! the same rules and do not get into each other's way. These decks make no
//! sound. At the start of a block they decide what happens in the frames that
//! somebody may read during it, and tell the lines of the settings concerned.
//! From then on every line finds its value by itself, on whatever thread and at
//! whatever latency it is read.
use super::{live::report::Report, performance::Opening, *};
use automation::Param;
use session::launcher::{sweeps, Mode, Quantum, Rail};

/// In a list of launches, the rows with automation clips have numbers of their
/// own behind those of all tracks.
const FIRST: usize = 1 << 16;
impl Rail {
    pub fn number(self) -> usize {
        match self {
            Self::Track(i) => FIRST + i,
            Self::Bus(id) => 2 * FIRST + id as usize,
        }
    }
    /// The row that has a number, or None for a track with its music.
    pub fn numbered(n: usize) -> Option<Self> {
        match n / FIRST {
            0 => None,
            1 => Some(Self::Track(n - FIRST)),
            _ => Some(Self::Bus((n - 2 * FIRST) as u16)),
        }
    }
}

/// Whether a command to a track or row, or to all of them, is for this one.
fn meant(rail: Rail, track: Option<usize>) -> bool {
    match (track, rail) {
        (None, _) => true,
        (Some(t), Rail::Track(i)) if t == i => true,
        (Some(t), rail) => t == rail.number(),
    }
}

/// The settings that the clips of a row move.
pub(super) fn moved(s: &Session, rail: Rail) -> Vec<Param> {
    let mut out: Vec<Param> = vec![];
    for c in sweeps::curves(s.sweeps(rail)) {
        if !c.points.is_empty() && !out.contains(&c.param) {
            out.push(c.param.clone());
        }
    }
    out
}

pub(super) use super::deck::Slots;
pub(super) fn slots(s: &Session, rail: Rail) -> Slots {
    let clip = |x: &session::launcher::Sweep| Arc::new(x.clip((s.bpm, s.rate)));
    let all = s.sweeps(rail).iter();
    all.map(|x| x.as_ref().map(clip)).collect()
}
fn follow(s: &Session, rail: Rail) -> u8 {
    match rail {
        Rail::Track(i) => s.tracks.get(i).map_or(0, |t| t.lane.follow),
        Rail::Bus(_) => 0,
    }
}
/// Other clips for one row.
pub struct Stock {
    number: usize,
    slots: Slots,
    follow: u8,
    later: bool,
}

impl Stock {
    /// The row that it is for, as `Rail::number` has it.
    pub(super) fn number(&self) -> usize {
        self.number
    }
    pub(super) fn of(s: &Session, rail: Rail, later: bool) -> Self {
        Self {
            number: rail.number(),
            slots: slots(s, rail),
            follow: follow(s, rail),
            later,
        }
    }
}

pub(super) struct Mover {
    pub rail: Rail,
    pub deck: deck::Deck,
    params: Vec<Param>,
    /// The transitions that the lines know about. None if the clips are others
    /// now, or the lines are.
    told: Option<u64>,
    /// Clips that wait for the next round of the one that plays, the frame
    /// where that begins, and the transitions until they came.
    held: Option<(Box<Stock>, u64, u64)>,
}
impl Mover {
    fn install(&mut self, slots: Slots, follow: u8) {
        self.deck.install(slots, follow, None, None, true);
        self.told = None;
    }
    fn stock(&mut self, new: Stock) {
        let at = self.deck.next_round(&new.slots).filter(|_| new.later);
        match at {
            Some(at) => {
                self.deck.restock(&new.slots, new.follow);
                self.held = Some((Box::new(new), at, self.deck.turns));
            }
            None => {
                self.held = None;
                self.install(new.slots, new.follow);
            }
        }
    }
    /// How far there is nothing to do for clips that wait, `limit` at most.
    /// They are laid when their frame has come.
    fn held_until(&mut self, now: u64, limit: u64) -> u64 {
        let Some((_, at, turns)) = &self.held else {
            return limit;
        };
        let turned = *turns != self.deck.turns;
        let next = self.deck.next_turn().map_or(*at, |t| t.min(*at));
        if next > now && !turned {
            return limit.min(next);
        }
        let turns = self.deck.next_turn().is_some_and(|t| t <= now);
        let fresh = *at == now && !turned && !turns;
        if let Some((new, ..)) = self.held.take() {
            self.deck.waited = Some(fresh);
            self.install(new.slots, new.follow);
            self.deck.waited = None;
        }
        limit
    }
}

pub(super) fn all(
    s: &Session,
    start: u64,
    cycle: bool,
    map: &Arc<[session::Section]>,
) -> Vec<Mover> {
    let one = |rail: Rail| {
        let bank = (slots(s, rail), follow(s, rail));
        Mover {
            rail,
            deck: deck::Deck::alone(rail.number(), bank, s, start, cycle, map.clone()),
            params: moved(s, rail),
            told: Some(0),
            held: None,
        }
    };
    s.swept().map(one).collect()
}

impl Graph {
    /// Every deck there is, those that make no sound last.
    pub(super) fn decks(&self) -> impl Iterator<Item = &deck::Deck> {
        let movers = self.movers.iter().map(|m| &m.deck);
        self.sources.iter().map(|s| &s.deck).chain(movers)
    }
    /// Whether something is launched, or waits to be.
    pub(super) fn busy(&self) -> bool {
        self.decks().any(|d| d.busy())
    }
    /// Decide what the automation clips do in the frames that may be read in
    /// the next block, and tell the lines.
    pub(super) fn turn_movers(&mut self) {
        if self.movers.is_empty() {
            return;
        }
        let until = self.now + self.delay() + BLOCK as u64;
        let mut movers = std::mem::take(&mut self.movers);
        for m in &mut movers {
            if m.told.is_none() {
                let at = m.deck.settled();
                self.tell_lines(m, at);
            }
            while m.deck.settled() < until {
                let at = m.deck.settled();
                let limit = m.held_until(at, until);
                m.deck.advance(at, limit, None);
                if m.told != Some(m.deck.turns) {
                    self.tell_lines(m, at);
                }
            }
        }
        self.movers = movers;
    }
    fn tell_lines(&mut self, m: &mut Mover, at: u64) {
        m.told = Some(m.deck.turns);
        let scene = m.deck.scene();
        for param in &m.params {
            self.line(m.rail.owner(), param, |l| l.lead(param, at, &scene));
        }
    }
    /// Go on from the clips that another graph plays.
    pub(super) fn adopt_movers(&mut self, old: &mut Graph) {
        let from = old.now + old.delay();
        for new in &mut self.movers {
            let mut all = old.movers.iter_mut();
            match all.find(|m| m.rail == new.rail) {
                Some(old) => {
                    let own = (new.deck.quantum, new.deck.habits);
                    let (slots, follow) = new.deck.surrender();
                    std::mem::swap(&mut new.deck, &mut old.deck);
                    (new.deck.quantum, new.deck.habits) = own;
                    new.install(slots, follow);
                }
                // Nothing of it was launched before.
                None => new.deck.catch_up(from),
            }
        }
        // A row without automation clips any more is given back. One that the
        // other part of the project plays is not.
        let away = |rail| match rail {
            Rail::Track(i) => self.sources.get(i).is_some_and(|s| s.away),
            Rail::Bus(id) => self.router.as_ref().is_some_and(|r| r.gone(id)),
        };
        let gone = |m: &&mut Mover| {
            !away(m.rail) && self.movers.iter().all(|n| n.rail != m.rail)
        };
        for m in old.movers.iter_mut().filter(gone).filter(|m| m.deck.busy()) {
            m.deck.queue(None, false, m.deck.settled());
        }
    }
    pub(super) fn open_movers(&mut self, opening: Opening, second: bool, tx: &Report) {
        let Some((track, slot)) = opening else { return };
        let mine = |m: &&mut Mover| meant(m.rail, track) && m.deck.mode(slot).is_some();
        for m in self.movers.iter_mut().filter(mine) {
            m.deck.report = Some(tx.clone());
            m.deck.queue_by(Some(slot), false, m.deck.begin, second);
        }
    }
    pub(super) fn launch_movers(
        &mut self,
        track: Option<usize>,
        slot: Option<usize>,
        (stop, second): (bool, bool),
        tx: &Report,
    ) {
        let after = self.now + self.delay();
        for m in self.movers.iter_mut().filter(|m| meant(m.rail, track)) {
            let deck = &mut m.deck;
            let there = match slot {
                Some(j) => deck.mode(j).is_some(),
                None => deck.busy(),
            };
            let frame = deck.boundary(after, deck.quantum_by(slot, second));
            if !there || deck.lap.is_none() && frame >= self.rate.most() {
                continue;
            }
            deck.report = Some(tx.clone());
            deck.queue_by(slot, stop, frame, second);
        }
    }
    fn mover(&mut self, track: usize, slot: usize) -> Option<&mut Mover> {
        let mine = |m: &&mut Mover| meant(m.rail, Some(track)) && m.deck.mode(slot).is_some();
        self.movers.iter_mut().find(mine)
    }
    /// Press a slot with an automation clip. False if there is none.
    pub(super) fn press_mover(
        &mut self,
        track: usize,
        slot: usize,
        second: bool,
        tx: &Report,
    ) -> bool {
        let Some(m) = self.mover(track, slot) else {
            return false;
        };
        let row = Some(m.rail.number());
        let on = m.deck.destined() == Some(slot);
        match on && m.deck.mode(slot) == Some(Mode::Toggle) {
            true => self.launch_movers(row, None, (true, second), tx),
            false => self.launch_movers(row, Some(slot), (false, second), tx),
        }
        true
    }
    /// Let go of one. False if there is none.
    pub(super) fn let_go_mover(&mut self, track: usize, slot: usize, tx: &Report) -> bool {
        let after = self.now + self.delay();
        let Some(m) = self.mover(track, slot) else {
            return false;
        };
        let Some(how) = m.deck.holding(slot).filter(|h| h.held()) else {
            return true;
        };
        m.deck.report = Some(tx.clone());
        if !how.gate {
            m.deck.let_go(slot, after);
            return true;
        }
        // Let go before it began: it never plays.
        m.deck.cancel(None);
        if let Some(second) = m.deck.held_by(slot) {
            let row = Some(m.rail.number());
            self.launch_movers(row, None, (true, second), tx);
        }
        true
    }
    pub(super) fn cancel_movers(&mut self, track: usize) {
        let mine = |m: &&mut Mover| meant(m.rail, Some(track));
        self.movers.iter_mut().filter(mine).for_each(|m| m.deck.cancel(None));
    }
    pub(super) fn quantize_movers(&mut self, q: Quantum) {
        self.movers.iter_mut().for_each(|m| m.deck.quantum = q);
    }
    /// The automation clip that plays in a row starts again.
    pub(super) fn again_mover(
        &mut self,
        row: usize,
        from: Option<u64>,
        now: bool,
        tx: &Report,
    ) {
        let after = self.now + self.delay();
        let mut all = self.movers.iter_mut();
        let Some(m) = all.find(|m| m.rail.number() == row) else {
            return;
        };
        let deck = &mut m.deck;
        let Some(slot) = deck.playing() else { return };
        let q = match now {
            true => Quantum::Off,
            false => deck.quantum_of(Some(slot)),
        };
        let frame = deck.boundary(after, q);
        if deck.lap.is_some() || frame < self.rate.most() {
            deck.report = Some(tx.clone());
            deck.again(from, frame);
        }
    }
    pub(super) fn stock(&mut self, new: Stock, tx: &Report) {
        let mut all = self.movers.iter_mut();
        if let Some(m) = all.find(|m| m.rail.number() == new.number) {
            m.deck.report = Some(tx.clone());
            m.stock(new);
        }
    }
}

/// What a playback knows of the automation clips it plays.
pub(super) struct Row {
    rail: Rail,
    filled: Vec<bool>,
    moved: Vec<Param>,
}
pub(super) fn rows(s: &Session) -> Vec<Row> {
    let s = &*s.awake();
    let row = |rail| Row {
        rail,
        filled: s.sweeps(rail).iter().map(Option::is_some).collect(),
        moved: moved(s, rail),
    };
    s.swept().map(row).collect()
}
impl Playback {
    /// Whether an automation clip lies in a slot of any row, or of one.
    pub(super) fn sweeps_at(&self, track: Option<usize>, slot: usize) -> bool {
        let rows = self.rows.borrow();
        let mut rows = rows.iter().filter(|r| meant(r.rail, track));
        rows.any(|r| r.filled.get(slot) == Some(&true))
    }
    /// Whether the automation clips of another state of the project can be
    /// played by what plays now: every row and setting that they need is there.
    pub fn takes_sweeps(&self, s: &Session) -> bool {
        let new = rows(s);
        let old = self.rows.borrow();
        new.len() == old.len()
            && new.iter().zip(old.iter()).all(|(n, o)| {
                n.rail == o.rail && n.moved.iter().all(|p| o.moved.contains(p))
            })
    }
    /// Other automation clips for one row, heard at once or from the next round
    /// of the one that plays.
    pub fn sweep(&self, s: &Session, rail: Rail, later: bool) -> Result<()> {
        let s = &*s.awake();
        let mut rows = self.rows.borrow_mut();
        let row = rows.iter_mut().find(|r| r.rail == rail);
        let row = row.context("This row had no automation clips")?;
        row.filled = s.sweeps(rail).iter().map(Option::is_some).collect();
        if !later {
            self.feedback.banked.borrow_mut().push(rail.number());
        }
        let stock = Stock::of(&s.at_own(), rail, later);
        self.command(performance::Command::Sweep(Box::new(stock)))
    }
}
