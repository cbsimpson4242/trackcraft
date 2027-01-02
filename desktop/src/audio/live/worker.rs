// SPDX-License-Identifier: GPL-3.0-or-later
//! The thread that mixes the rest of a project while a part of it is played
//! live. It runs ahead as far as the whole mix would, and hands what it makes
//! to the callback in parcels. What the window says goes through here to both
//! parts, and what the callback says comes back this way, since neither the
//! window nor the locks that it takes are for the callback.
use super::{
    front::{Bond, Door, Due, Ends, Front, News, Next, Spent, Word},
    hands::Hand,
    inputs::Outside,
    memory,
    pages::Sheet,
    news::To,
    parcel::Parcel,
    report::Report,
    tail::{Ears, Tail},
    Side, Split,
};
use crate::{
    audio::{
        crew::Meter, deck::Launch, io::bay, levels, modulation::Scope,
        performance::{Board, Command},
        rest::Turning, routing, takes::Tap, Frame, Graph, Update, BLOCK,
    },
    session::{stretch::Haste, Session},
};
use anyhow::Result;
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::{
        atomic::Ordering::Relaxed,
        mpsc, Arc,
    },
    thread,
    time::Duration,
};

/// The other ends of the queues of a `Front`.
pub(in crate::audio) struct Back {
    full: Producer<Parcel>,
    empty: Consumer<Parcel>,
    news: Producer<News>,
    sheets: Producer<Sheet>,
    words: Consumer<Word>,
    used: Consumer<Spent>,
    launched: Consumer<Launch>,
    loud: Consumer<Frame>,
    bond: Arc<Bond>,
    /// Parcels that nobody has.
    free: Vec<Parcel>,
    /// As many as the live part may hold.
    held: usize,
}
/// How many commands, messages and launches may be under way.
const NEWS: usize = 1024;
const WORDS: usize = 8192;
/// Pages of files on their way.
const SHEETS: usize = 1 << 16;
/// By how many parcels a playback may grow.
const MORE: usize = 1024;
/// Notes and messages that may wait for the window.
const SAID: usize = 1 << 18;
/// What a live part may need in the callback, and what each instrument in it
/// needs on top: after a jump or a change the voices before sound on, while
/// others begin. Each of the two takes about four million bytes.
const OWN: usize = 1 << 24;
const VOICES: usize = 10 << 20;
/// Blocks of the mix whose loudness has not been measured.
const LOUD: usize = BLOCK * 128;

/// Everything that lies between a live part and the rest: what the thread of
/// the rest has of it, and the live part for the callback. What is done by
/// hand comes out of `door`, and `open` launches what begins with the song.
#[allow(clippy::too_many_arguments)] // All of it is made by whoever opens the song.
pub(in crate::audio) fn join(
    mut live: Graph,
    (media, played): (Arc<Session>, &[usize]),
    mut tail: Tail,
    (rate, counting): (u32, [u64; 2]),
    door: Door,
    turned: Option<Turning>,
    fed: bool,
    open: impl FnOnce(&mut Graph, &Report),
) -> (Apart, Front) {
    let held = furnish(&mut live, &media);
    let strands = live.joint.as_ref().map_or(0, |j| j.strands());
    // As far ahead as the queue of a whole mix reaches.
    let queue = bay::QUEUE * live.rate.fold() / BLOCK;
    let count = held + queue;
    // Later parts may hold more of them.
    let (full, filled) = RingBuffer::new(count + MORE);
    let (empty, emptied) = RingBuffer::new(count + MORE);
    let (news, heard) = RingBuffer::new(NEWS);
    let (words, said) = RingBuffer::new(WORDS);
    let (told, sheets) = RingBuffer::new(SHEETS);
    let (used, gone) = RingBuffer::new(16);
    let (launched, launches) = RingBuffer::new(WORDS);
    let (loud, sounds) = RingBuffer::new(LOUD);
    let bond = Arc::new(Bond::default());
    let ahead = live.joint.as_ref().map_or(0, |j| j.reach().1);
    bond.at.store(live.lead() as i64 - counting[0] as i64 + ahead, Relaxed);
    bond.parcels.store(count, Relaxed);
    let back = Back {
        full,
        empty: emptied,
        news,
        sheets: told,
        words: said,
        used: gone,
        launched: launches,
        loud: sounds,
        bond: bond.clone(),
        free: (0..count).map(|_| Parcel::new(strands)).collect(),
        held,
    };
    let ends = Ends {
        full: filled,
        empty,
        news: heard,
        sheets,
        words,
        used,
        door,
        bond,
    };
    let report = Report::live(launched);
    live.tell_to(&report);
    open(&mut live, &report);
    let out = tail.ears.levels.out.clone();
    let measure = || levels::Tap::new(out.clone(), live.rate);
    let split = live.joint.as_ref().map(|j| j.split.clone());
    let split = split.unwrap_or_default();
    let (rest, own) = share(std::mem::take(&mut tail.ears.taps), &split);
    tail.ears.taps = own;
    tail.ears.levels.away = Some(loud);
    let apart = Apart {
        ears: Ears {
            own: live.rate,
            gauge: tail.ears.gauge,
            taps: rest,
            peaks: tail.ears.peaks.clone(),
            routes: tail.ears.routes.clone(),
            levels: measure(),
            made: tail.ears.made,
        },
        measure: measure(),
        back,
    };
    let hands = hands(&media, played);
    let front = Front::new(
        live,
        media,
        tail,
        ends,
        report,
        (rate, counting),
        hands,
        turned,
        fed,
    );
    (apart, front)
}
/// Give a live part room for what it needs of the rest at a time, and return
/// how many parcels that are.
fn furnish(live: &mut Graph, s: &Session) -> usize {
    for (t, source) in s.tracks.iter().zip(&mut live.sources) {
        source.outside = (!source.away).then(|| Outside::new(t.takes_notes()));
    }
    // Delay lines are as much longer at a high rate.
    memory::prepare((OWN + VOICES * live.instruments()) * live.rate.fold());
    let late = live.lead();
    let Some(j) = &mut live.joint else { return 0 };
    let (back, ahead) = j.reach();
    let mut held = (ahead - back) as usize / BLOCK + 4;
    if j.wired() {
        // What goes out to hardware is read from before the song begins on.
        held += (ahead as usize + late) / BLOCK + 1;
    }
    j.window = super::parcel::Window::new(held);
    held
}
fn hands(s: &Session, played: &[usize]) -> Vec<(usize, Hand)> {
    let all = played.iter().filter_map(|i| {
        let t = s.tracks.get(*i)?;
        Some((*i, Hand::of(super::board::number(s, *i), t)))
    });
    all.collect()
}
/// Recordings of single tracks and buses, and those of the live part with what
/// leaves the master.
fn share(taps: Vec<Tap>, split: &Split) -> (Vec<Tap>, Vec<Tap>) {
    let rest = |t: &Tap| {
        let node = t.node(split.tracks);
        node.is_some_and(|i| split.has(Side::Rest, i))
    };
    taps.into_iter().partition(rest)
}
impl Back {
    /// Pass on what the callback has said, and take apart what it is done with.
    fn attend(
        &mut self,
        board: &Board,
        tell: &mpsc::Sender<Launch>,
        measure: &mut levels::Tap,
    ) -> Result<()> {
        while let Ok(e) = self.launched.pop() {
            board.announce(e, tell);
        }
        while let Ok(word) = self.words.pop() {
            match word {
                Word::Pulse(p) => push(&board.midi, board.told_pulse(p), SAID),
                Word::Letter(seat, l) => push(&board.letters, (seat, board.told_letter(l)), SAID),
                Word::Sent(s) if board.recording.load(Relaxed) => {
                    push(&board.heard, board.told_sent(s), SAID)
                }
                Word::Sent(_) => {}
                Word::Struck(s) => board.struck_at(s),
                Word::Fault(e) => return Err(e),
            }
        }
        let mut buf = [[0.; 2]; BLOCK];
        while self.loud.slots() >= BLOCK {
            buf.fill_with(|| self.loud.pop().unwrap_or_default());
            measure.mix(&buf);
        }
        while self.used.pop().is_ok() {}
        memory::sweep();
        Ok(())
    }
    /// Hardly anything is left of what was made beforehand.
    /// Somebody who has just taken over has the queue of the one before, and
    /// so many parcels are `made` since.
    fn low(&self, made: usize) -> bool {
        let most = self.bond.parcels.load(Relaxed).saturating_sub(self.held);
        let ahead = most.saturating_sub(self.free.len());
        ahead < most / 3 && made > most / 3 + self.held
    }
    fn gone(&self) -> bool {
        self.full.is_abandoned() || self.bond.over.load(Relaxed)
    }
}
fn push<T>(to: &std::sync::Mutex<std::collections::VecDeque<T>>, x: T, most: usize) {
    if let Ok(mut all) = to.lock() {
        if all.len() < most {
            all.push_back(x);
        }
    }
}

/// Both parts of a project for a song that goes on.
pub(in crate::audio) struct Parts {
    pub rest: Graph,
    pub live: Box<Graph>,
    pub media: Arc<Session>,
    /// Tracks that are played by hand.
    pub played: Vec<usize>,
    /// Where everything by hand comes out, if nothing was live before.
    pub door: Option<Door>,
}
impl Parts {
    /// The next block is the last one of a whole mix. Where the parts differ
    /// from it, it ends softly.
    pub fn close(&mut self, whole: &mut Graph) -> Turning {
        let turning = self.rest.marks.against(&whole.marks);
        whole.finish(&mut self.rest);
        whole.finish(&mut self.live);
        whole.veil(&turning, [1., 0.]);
        turning
    }
    /// Go on with what the whole mix has done so far.
    pub fn open(&mut self, whole: &mut Graph, turning: &Turning) -> Result<()> {
        self.rest.succeed(whole, true)?;
        self.rest.veil(turning, [0., 1.]);
        self.live.succeed(whole, true)?;
        Ok(())
    }
}
/// What the thread of the rest has instead of the end of the mix.
pub(in crate::audio) struct Apart {
    pub ears: Ears,
    /// What measures the loudness of the mix, which the callback does not.
    pub measure: levels::Tap,
    pub back: Back,
}
/// Everything that this thread needs.
pub(in crate::audio) struct Rest {
    pub graph: Graph,
    pub media: Arc<Session>,
    pub apart: Apart,
    pub watched: routing::Watched,
    pub looked: routing::Looked,
    pub shown: Arc<Scope>,
    pub meter: Meter,
    pub board: Arc<Board>,
    pub updates: mpsc::Receiver<Update>,
    pub events: mpsc::Sender<Launch>,
    pub fresh: mpsc::Receiver<Launch>,
    pub tell: mpsc::Sender<Launch>,
    pub ready: Option<mpsc::SyncSender<()>>,
    /// Other parts that take over with the next block.
    pub next: Option<(Graph, Arc<Session>, Turning)>,
    /// The song stands still, and nothing of it is mixed.
    pub idle: bool,
    /// How much time there is for stretched sound that is not written yet.
    pub haste: Haste,
    /// Parcels that were made here.
    pub made: usize,
}
impl Rest {
    pub fn run(mut self) -> Result<()> {
        let report = Report::from(&self.events);
        while self.idle && !self.apart.back.gone() && !self.board.halted.load(Relaxed) {
            self.attend()?;
            self.heed(&report)?;
            if let Some(r) = self.ready.take() {
                let _ = r.send(());
            }
            thread::sleep(Duration::from_millis(2));
        }
        while !self.apart.back.gone() && !self.board.halted.load(Relaxed) {
            self.attend()?;
            while let Ok(p) = self.apart.back.empty.pop() {
                self.apart.back.free.push(p);
            }
            if !self.apart.back.free.is_empty() {
                if self.waits() {
                    if let Some(r) = self.ready.take() {
                        let _ = r.send(());
                    }
                    thread::sleep(Duration::from_micros(500));
                    continue;
                }
                self.heed(&report)?;
            }
            let Some(mut parcel) = self.apart.back.free.pop() else {
                if let Some(r) = self.ready.take() {
                    let _ = r.send(());
                }
                thread::sleep(Duration::from_millis(1));
                continue;
            };
            parcel.frames = 0;
            self.made += 1;
            if let Some(j) = &mut self.graph.joint {
                j.parcel = Some(parcel);
            }
            let mut buf = [[0.; 2]; BLOCK];
            let on = self.ready.is_none();
            // What is made before anything is heard may take its time.
            if on {
                self.haste.live(self.apart.back.low(self.made));
            }
            let n = self.meter.time(&mut self.graph, on, |g| g.turn(&mut buf))?;
            let parcel = self.graph.joint.as_mut().and_then(|j| j.parcel.take());
            if let Some(n) = self.graph.due(n) {
                self.apart.ears.aside(&mut self.graph, n);
            }
            self.board.publish(&self.graph, &self.fresh, &self.tell);
            self.board.collect(&mut self.graph);
            self.board.collect_heard(&mut self.graph);
            // What the callback reads in these frames gets there before them.
            let sheets = &mut self.apart.back.sheets;
            self.graph.scouted(&mut |s| drop(sheets.push(s)));
            if let Some(p) = parcel {
                let _ = self.apart.back.full.push(p);
            }
        }
        // The song may have been stopped under the hands of somebody.
        self.send(News::Now(Update::Rest));
        // What the callback still says is heard.
        self.attend()
    }
    /// What hardware gives back for the next block is still on its way, and
    /// there is time to wait for it.
    fn waits(&mut self) -> bool {
        let low = (bay::LOW * self.graph.rate.fold()) as i64;
        let near = self.graph.now as i64 - self.apart.back.bond.at.load(Relaxed) < low;
        !near && self.graph.wanting()
    }
    fn attend(&mut self) -> Result<()> {
        let Apart { measure, back, .. } = &mut self.apart;
        back.attend(&self.board, &self.tell, measure)
    }
    /// What the window says, for both parts.
    fn heed(&mut self, report: &Report) -> Result<()> {
        if let Some((rest, media, turning)) = self.next.take() {
            self.change(rest, media, turning)?;
        }
        while self.apart.back.news.slots() > 2 && self.next.is_none() {
            let Ok(news) = self.updates.try_recv() else {
                break;
            };
            let split = self.graph.joint.as_ref().map(|j| j.split.clone());
            self.pass(news, &split.unwrap_or_default(), report);
            // Nothing is mixed here while the song stands, so the next block
            // is not waited for. What ends softly in the last block of the
            // callback would be silent until then.
            if let Some((rest, media, turning)) = self.next.take_if(|_| self.idle) {
                self.change(rest, media, turning)?;
            }
        }
        Ok(())
    }
    /// The next block is the last one of these parts.
    fn prepare(&mut self, mut parts: Box<Parts>) {
        let frame = self.graph.cursor.position();
        let busy = self.graph.busy() || self.apart.back.bond.busy.load(Relaxed);
        if !busy && frame >= parts.rest.end as i64 {
            // The last moments of a song are left as they are.
            return;
        }
        let turning = parts.rest.marks.against(&self.graph.marks);
        self.graph.finish(&mut parts.rest);
        self.graph.finish(&mut parts.live);
        let held = furnish(&mut parts.live, &parts.media);
        let strands = parts.live.joint.as_ref().map_or(0, |j| j.strands());
        let back = &mut self.apart.back;
        let more = held.saturating_sub(back.held);
        back.free.extend((0..more).map(|_| Parcel::new(strands)));
        back.held = held.max(back.held);
        back.bond.parcels.fetch_add(more, Relaxed);
        self.graph.veil(&turning, [1., 0.]);
        for g in [&mut parts.rest, &mut parts.live] {
            g.watch(&self.watched);
            g.look(&self.looked);
            g.show(&self.shown);
        }
        let next = Next {
            graph: parts.live,
            media: parts.media.clone(),
            hands: hands(&parts.media, &parts.played),
            turning: turning.clone(),
        };
        self.send(News::At(self.moment(), Due::Turn(Box::new(next))));
        self.next = Some((parts.rest, parts.media, turning));
    }
    fn change(&mut self, mut rest: Graph, media: Arc<Session>, turning: Turning) -> Result<()> {
        rest.succeed(&mut self.graph, true)?;
        rest.tell_to(&Report::from(&self.events));
        rest.veil(&turning, [0., 1.]);
        let old = std::mem::replace(&mut self.graph, rest);
        self.media = media;
        self.send(News::At(self.moment(), Due::Take(Box::new(old))));
        Ok(())
    }
    fn pass(&mut self, news: Update, split: &Split, report: &Report) {
        let buses = self.media.routing.buses.iter().map(|b| b.id);
        let buses: Vec<u16> = buses.collect();
        let to = split.concerns(&news, &buses);
        match &news {
            Update::Watch(all) => self.watched = all.clone(),
            Update::Look(all) => self.looked = all.clone(),
            _ => {}
        }
        let now = self.moment();
        match (news, to) {
            (Update::Taps(all), _) => {
                let (rest, live) = share(all, split);
                self.apart.ears.taps = rest;
                self.send(News::Now(Update::Taps(live)));
            }
            (Update::Parts(parts), _) => self.prepare(parts),
            (Update::Crew(pool), _) => self.meter.swap(&mut self.graph, pool),
            // Both decide about clips at the same frame.
            (Update::Live(command), To::Both) => {
                if let Some(twin) = command.twin() {
                    self.send(News::At(now, Due::Command(twin)));
                }
                self.graph.command(command, report);
            }
            (Update::Live(mut command), To::One(Side::Live)) => {
                if let Command::Bank(b) = &mut command {
                    self.graph.stock_scout(b);
                }
                self.send(News::At(now, Due::Command(command)))
            }
            (news, To::Both) => {
                if let Some(twin) = news.twin() {
                    self.send(News::Now(twin));
                }
                self.graph.heed(news, report);
            }
            (news, To::One(Side::Live)) => self.send(News::Now(news)),
            (news, To::One(Side::Rest)) => self.graph.heed(news, report),
        }
    }
    /// The frame that this thread has come to. What it says while the song
    /// stands is for the next block.
    fn moment(&self) -> u64 {
        if self.idle { 0 } else { self.graph.now }
    }
    fn send(&mut self, news: News) {
        let _ = self.apart.back.news.push(news);
    }
}
