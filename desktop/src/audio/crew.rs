// SPDX-License-Identifier: GPL-3.0-or-later
//! The threads and the load meter of a running playback. The threads are made
//! and ended here, by whoever holds the `Playback`. The audio thread only
//! trades one set for another between two blocks.
use super::{
    load::{Costs, Gauge, Hand, Load},
    pool::{self, Pool},
    *,
};
use rtrb::RingBuffer;
use std::{
    cell::{Cell, RefCell},
    time::Instant,
};

/// The window's end.
pub(super) struct Crew {
    load: Arc<Load>,
    costs: Arc<Costs>,
    /// What the part that is played live costs.
    hands: Arc<Costs>,
    /// Threads that were traded in, to be ended here.
    old: RefCell<Consumer<Pool>>,
    threads: Cell<usize>,
    /// The audio thread has real-time priority.
    ahead: Cell<bool>,
}
/// The audio thread's end.
pub(super) struct Meter {
    gauge: Gauge,
    old: Producer<Pool>,
}

impl Crew {
    /// Threads as they are set for a mix that is about to start.
    pub fn hire(graph: &mut Graph) -> (Self, Meter, Hand) {
        let tracks = graph.sources.len();
        let buses = graph.router.as_ref().map_or(0, |r| r.len() - tracks);
        let load = Arc::new(Load::both(tracks, buses, graph.rate));
        let costs = Arc::new(Costs::new(tracks, buses));
        let hands = Arc::new(Costs::new(tracks, buses));
        let beside = load.hand().expect("both are counted");
        let hand = Hand::new(beside, hands.clone(), tracks);
        let (tx, rx) = RingBuffer::new(8);
        graph.pool = Pool::live(pool::threads());
        graph.costs = Some(costs.clone());
        graph.mixer.time();
        let crew = Self {
            load: load.clone(),
            costs,
            hands,
            old: rx.into(),
            threads: graph.threads().into(),
            ahead: false.into(),
        };
        let meter = Meter {
            gauge: Gauge::new(load),
            old: tx,
        };
        (crew, meter, hand)
    }
    /// The thread that hands out the work is as urgent as those that help it.
    /// On its own it stays an ordinary one, far ahead of the speakers.
    pub fn raise(&self, audio: &JoinHandle<Result<()>>) {
        let ahead = self.threads.get() > 1 && pool::granted() == Some(true);
        if self.ahead.replace(ahead) != ahead {
            pool::prefer(audio, ahead);
        }
    }
    /// Another graph for the same playback can have more buses.
    pub fn grow(&self, tracks: usize, buses: usize) {
        self.load.grow(buses);
        self.costs.grow(tracks + buses);
        self.hands.grow(tracks + buses);
    }
    /// End the threads that were traded in.
    fn sweep(&self) {
        while self.old.borrow_mut().pop().is_ok() {}
    }
}
impl Meter {
    /// Render a block and take its time. While the queue is filled for the
    /// first time nobody waits for a block, so none of those is late.
    pub fn block(&mut self, g: &mut Graph, out: &mut [Frame; BLOCK], on: bool) -> Result<usize> {
        self.time(g, on, |g| g.block(out))
    }
    /// The same for anything that takes a block of time.
    pub fn time<T>(
        &mut self,
        g: &mut Graph,
        on: bool,
        work: impl FnOnce(&mut Graph) -> Result<T>,
    ) -> Result<T> {
        let began = Instant::now();
        let n = work(g)?;
        if on {
            let (tracks, threads) = (g.sources.len(), g.threads());
            let costs = g.costs.as_deref();
            if let Some(costs) = costs.filter(|_| threads == 1) {
                // One thread takes these times apart from the rest.
                (0..tracks).for_each(|i| costs.count(i, g.mixer.spent(i)));
            }
            self.gauge.block(began.elapsed(), costs, tracks, threads);
        }
        Ok(n)
    }
    /// Go on with other threads, and give the old ones back to be ended.
    pub fn swap(&mut self, graph: &mut Graph, pool: Option<Pool>) {
        if let Some(old) = std::mem::replace(&mut graph.pool, pool) {
            let _ = self.old.push(old);
        }
    }
}
impl Graph {
    fn threads(&self) -> usize {
        self.pool.as_ref().map_or(1, Pool::threads)
    }
}
impl Playback {
    /// How hard the engine works. The window looks here again and again.
    pub fn load(&self) -> &Load {
        self.crew.sweep();
        &self.crew.load
    }
    /// Mix on as many threads as are set now. Nothing that plays notices.
    pub fn recrew(&self) {
        let crew = &self.crew;
        crew.sweep();
        let threads = pool::threads();
        if threads == crew.threads.get() || self.done() {
            return;
        }
        let pool = Pool::live(threads);
        crew.threads.set(pool.as_ref().map_or(1, Pool::threads));
        if let Some(worker) = &self.worker {
            crew.raise(worker);
        }
        let _ = self.changes.send(Update::Crew(pool));
    }
}
