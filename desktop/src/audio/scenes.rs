// SPDX-License-Identifier: GPL-3.0-or-later
//! What follows a whole scene. The graph remembers the scene that was launched
//! last and, once its bars are over, queues the next one on every track with a
//! clip there. That happens between blocks, before any track gets there, so it
//! is the same for any number of threads. Tracks then report it like any other
//! launch, which is how a recorded performance has it as well.
use super::{
    deck::draw,
    live::report::Report,
    *,
};
use session::{
    follow::{Follow, Goal},
    launcher::{Quantum, MAX_SCENES},
};

pub(super) struct Scenes {
    follows: Vec<Option<Follow>>,
    seed: u64,
    running: Option<Running>,
    /// Room to list the scenes with something in them.
    filled: Vec<usize>,
}
#[derive(Clone)]
struct Running {
    scene: usize,
    /// Performance frame it began on.
    at: u64,
    /// When something follows it.
    due: Option<u64>,
    /// It began in a playback before this one, where everybody heard of it.
    on: bool,
    tx: Report,
}
pub(super) fn follows(s: &Session) -> Vec<Option<Follow>> {
    s.launcher.scenes.iter().map(|x| x.follow).collect()
}
impl Scenes {
    pub fn new(s: &Session) -> Self {
        Self {
            follows: follows(s),
            seed: s.launcher.seed,
            running: None,
            filled: Vec::with_capacity(MAX_SCENES),
        }
    }
    pub fn seed(&mut self, seed: u64) {
        self.seed = seed;
    }
    /// The scene that was launched last, and the frame it begins on.
    pub fn latest(&self) -> Option<(i64, u16)> {
        let run = self.running.as_ref().filter(|run| !run.on)?;
        Some((run.at as i64, run.scene as u16))
    }
    /// The one that runs as one number, for other threads.
    pub fn told(&self) -> u64 {
        let run = self.running.as_ref();
        run.map_or(0, |run| (run.at << 16 | run.scene as u64) + 1)
    }
    pub fn heard(told: u64) -> Option<(usize, u64)> {
        let x = told.checked_sub(1)?;
        Some((x as usize & 0xFFFF, x >> 16))
    }
    /// Go on with one that began at `at` in the playback before.
    pub fn resume(
        &mut self,
        (scene, at): (usize, u64),
        old: &deck::Before,
        deck: &deck::Deck,
        tx: &Report,
    ) {
        let bars = self.follow(scene).map(|f| f.bars);
        let due = bars.map(|bars| {
            let due = session::follow::after(old.map, old.lap, at, bars, 0).max(at + 1);
            let due = match deck.quantum {
                Quantum::Off => due,
                q => session::launcher::rounds::line_after(old.map, old.lap, due - 1, q),
            };
            deck.near_line(old.frame(due, deck).0, deck.quantum)
        });
        self.running = Some(Running {
            scene,
            at: deck.begin,
            due,
            on: true,
            tx: tx.clone(),
        });
    }
    /// Nothing follows any more.
    pub fn end(&mut self) {
        self.running = None;
    }
    fn follow(&self, scene: usize) -> Option<Follow> {
        *self.follows.get(scene)?
    }
    /// When something follows a scene that began at `at`.
    fn due(&self, scene: usize, at: u64, deck: &deck::Deck) -> Option<u64> {
        let bars = self.follow(scene)?.bars;
        let due = deck.after(at, bars, 0).max(at + 1);
        Some(match deck.quantum {
            Quantum::Off => due,
            q => deck.boundary(due - 1, q),
        })
    }
    /// A scene begins to play.
    pub fn start(
        &mut self,
        scene: usize,
        at: u64,
        deck: Option<&deck::Deck>,
        tx: &Report,
    ) {
        self.running = Some(Running {
            scene,
            at,
            due: deck.and_then(|d| self.due(scene, at, d)),
            on: false,
            tx: tx.clone(),
        });
    }
    /// Other next actions, from now on. One whose time has passed already
    /// comes at the end of another while.
    pub fn change(&mut self, follows: Vec<Option<Follow>>, deck: Option<&deck::Deck>, now: u64) {
        let Some(mut run) = self.running.take() else {
            self.follows = follows;
            return;
        };
        let same = self.follow(run.scene) == follows.get(run.scene).copied().flatten();
        self.follows = follows;
        if !same {
            run.due = deck.and_then(|d| {
                let mut due = self.due(run.scene, run.at, d)?;
                for _ in 0..1024 {
                    if due >= now {
                        break;
                    }
                    due = self.due(run.scene, due, d)?;
                }
                Some(due).filter(|d| *d >= now)
            });
        }
        self.running = Some(run);
    }
    /// Go on from another graph with the scene that plays.
    pub fn adopt(&mut self, old: &Self, deck: Option<&deck::Deck>, now: u64) {
        let new = std::mem::replace(&mut self.follows, old.follows.clone());
        (self.seed, self.running) = (old.seed, old.running.clone());
        self.change(new, deck, now);
    }
}
impl Scenes {
    /// What follows is told here from now on.
    pub fn tell_to(&mut self, report: &Report) {
        if let Some(r) = &mut self.running {
            r.tx = report.clone();
        }
    }
}
impl Graph {
    /// Queue what follows the scene, if that comes before the end of the next
    /// block. Tracks with a latency are that much further already.
    pub(super) fn turn_scenes(&mut self) {
        self.turn_scene();
        self.stamp();
    }
    fn turn_scene(&mut self) {
        if self.scenes.running.is_none() {
            return;
        }
        let horizon = self.now + self.delay() + BLOCK as u64;
        let (scenes, sources) = (&mut self.scenes, &mut self.sources);
        let movers = &mut self.movers;
        while let Some(run) = scenes.running.take() {
            let Some(due) = run.due.filter(|due| *due < horizon) else {
                scenes.running = Some(run);
                return;
            };
            let Some(then) = scenes.follow(run.scene).map(|f| f.then) else {
                return;
            };
            scenes.filled.clear();
            let holds = |j: &usize| {
                sources.iter().any(|s| s.deck.mode(*j).is_some())
                    || movers.iter().any(|m| m.deck.mode(*j).is_some())
            };
            scenes.filled.extend((0..MAX_SCENES).filter(holds));
            let seed = &mut scenes.seed;
            let slot = match then.from(run.scene, &scenes.filled, |n| draw(seed, n)) {
                Goal::Stay => {
                    // It plays on, until another scene is launched.
                    scenes.running = Some(Running { due: None, ..run });
                    return;
                }
                Goal::Stop => None,
                Goal::Scene(j) => Some(j),
            };
            let silent = movers.iter_mut().map(|m| &mut m.deck);
            for deck in sources.iter_mut().map(|s| &mut s.deck).chain(silent) {
                let there = match slot {
                    Some(j) => deck.mode(j).is_some(),
                    None => deck.launched(),
                };
                // What was launched by hand for then or later comes first.
                if there && !deck.claimed(due) && due < deck.road.gauge.rate().most() {
                    deck.report = Some(run.tx.clone());
                    deck.plan(slot, slot.is_none(), due);
                }
            }
            if let Some(scene) = slot {
                scenes.start(scene, due, sources.first().map(|s| &s.deck), &run.tx);
            }
        }
    }
}
