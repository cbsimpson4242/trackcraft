// SPDX-License-Identifier: GPL-3.0-or-later
//! Hearing an input through the devices of its track.
//!
//! The mix is rendered well ahead of the speakers, which is no good for playing
//! along. So a thread of its own runs a second copy of each such track, with
//! nothing on it but the input, in the smallest blocks there are, and on an
//! output stream of its own. A recording is taken from the input ahead of all
//! this and never has it in it. Sends and buses belong to the mix, and the
//! monitor goes to the output without them.
use super::*;
use session::{Bpm, Clip, Session};

/// Blocks that may wait for the output. More than that is only delay.
const AHEAD: usize = 4;
/// How long a change of a gate takes, in frames at the rate of files.
const FADE: usize = 240;

/// A track that is listened to: the channels it takes, and whether they are
/// heard now.
#[derive(Clone)]
pub struct Voice {
    pub track: usize,
    pub picks: Vec<usize>,
}
struct Channel {
    graph: Box<Graph>,
    /// Where its two sides are in the queue.
    columns: [usize; 2],
    gate: Arc<AtomicBool>,
    level: f32,
}
enum News {
    Graph(usize, Box<Graph>),
    /// The song goes on at this tempo.
    Pace(Bpm),
}
pub struct Thru {
    voices: Vec<Voice>,
    /// What each track was built from.
    known: Vec<Session>,
    gates: Vec<Arc<AtomicBool>>,
    changes: mpsc::Sender<News>,
    worker: Option<JoinHandle<()>>,
    stream: Option<Stream>,
    plug: Option<io::rig::Plug>,
    halt: Arc<AtomicBool>,
    failed: Arc<Stats>,
    /// The tempo that all of them go at.
    bpm: Bpm,
    /// Tells its plug-in instances from those of the playback.
    tenant: u64,
}
/// A project with one track on it that plays only what it is given.
fn alone(s: &Session, track: usize) -> Result<Session> {
    let t = s.tracks.get(track).context("Choose a track")?;
    let mut t = t.clone();
    t.lane = session::Lane {
        clips: vec![Clip {
            start: s.rate.most() - 1,
            ..Clip::blank()
        }],
        slots: None,
        automation: vec![],
        pan_curve: vec![],
        curves: vec![],
        routing: Default::default(),
        record: Default::default(),
        midi: Default::default(),
        folder: 0,
        group: 0,
        bus: false,
        duck: false,
        solo: false,
        look: Default::default(),
        ..t.lane
    };
    t.lane.modular.relisten(|_| 0);
    // Hardware is for one at a time, and takes too long to play along.
    io::bay::silence(&mut t.lane);
    Ok(Session {
        tracks: vec![t],
        bpm: s.bpm,
        meter: s.meter,
        tempo: session::tempo::Tempo {
            under: s.tempo.under,
            ..Default::default()
        },
        master: s.master,
        rate: s.rate,
        ..Session::default()
    })
}
/// Its plug-ins run as those of a playback do: each is waited for only so long,
/// and goes on when the track around it changes. What they delay is heard late,
/// and never moves the take.
fn graph(s: &Session, tenant: u64) -> Result<Box<Graph>> {
    let stage = plugins::live::Stage::enter(tenant);
    let mut g = Graph::new(s, 0, false)?;
    drop(stage);
    g.sources[0].outside = Some(Box::new([[0.; 2]; BLOCK]));
    Ok(Box::new(g))
}
impl Thru {
    /// Listen to tracks through their devices. The input gives its sound from
    /// now on, until this is dropped or another one takes its place.
    pub fn open(
        line: &mut Line,
        s: &Session,
        voices: Vec<Voice>,
        config: &AudioConfig,
    ) -> Result<Self> {
        let (d, c, format) = device(false, config)?;
        let (mut thru, speaker) = Self::new(line, s, voices, c.sample_rate.0)?;
        thru.failed = speaker.stats.clone();
        let stream = speaker
            .open(&d, &c, format)
            .context("The monitor has no output. Use a shared output, or turn it off")?;
        stream.play()?;
        thru.stream = Some(stream);
        Ok(thru)
    }
    /// The same on a shared device: on the outputs that all of the tracks have,
    /// or where the master is heard.
    pub fn through(
        rig: &io::Rig,
        line: &mut Line,
        s: &Session,
        voices: Vec<Voice>,
    ) -> Result<Self> {
        let shape = rig.output()?;
        let feed = |v: &Voice| match s.tracks.get(v.track).map(|t| t.lane.routing.output) {
            Some(routing::Output::Port(jack)) => io::Feed::Port(jack),
            _ => io::Feed::Master,
        };
        let feeds: Vec<_> = voices.iter().map(feed).collect();
        let same = feeds.iter().all(|f| *f == feeds[0]);
        let feed = feeds.first().filter(|_| same);
        let feed = feed.copied().unwrap_or(io::Feed::Master);
        let (mut thru, speaker) = Self::new(line, s, voices, shape.rate)?;
        thru.failed = speaker.stats.clone();
        thru.plug = Some(rig.play(speaker, vec![feed], false, vec![])?);
        Ok(thru)
    }
    pub(in crate::audio) fn new(
        line: &mut Line,
        s: &Session,
        voices: Vec<Voice>,
        rate: u32,
    ) -> Result<(Self, Speaker)> {
        let mut picks: Vec<usize> = voices.iter().flat_map(|v| v.picks.clone()).collect();
        picks.sort_unstable();
        picks.dedup();
        ensure!(!picks.is_empty(), "Choose an input to listen to");
        let tenant = plugins::live::fresh();
        let place = |c: usize| picks.iter().position(|p| *p == c).unwrap_or(0);
        let (mut known, mut gates, mut all) = (vec![], vec![], vec![]);
        for v in &voices {
            let own = alone(s, v.track)?;
            let gate = Arc::new(AtomicBool::new(false));
            let first = v.picks.first().copied().unwrap_or(0);
            let last = v.picks.last().copied().unwrap_or(0);
            all.push(Channel {
                graph: graph(&own, tenant)?,
                columns: [place(first), place(last)],
                gate: gate.clone(),
                level: 0.,
            });
            gates.push(gate);
            known.push(own);
        }
        let (pipe, drain) = Pipe::new(picks, line.rate as usize / 4);
        let own = line.own;
        let (tx, speaker, _) = monitor(own.hz(), rate, own);
        let halt = Arc::new(AtomicBool::new(false));
        let (changes, news) = mpsc::channel();
        let (from, stop) = ((line.rate, own), halt.clone());
        let thread = thread::Builder::new().name("monitor".into());
        let worker = thread.spawn(move || run(drain, tx, all, news, from, stop))?;
        line.swap(THRU, Some(pipe))?;
        let thru = Self {
            voices,
            known,
            gates,
            changes,
            worker: Some(worker),
            stream: None,
            plug: None,
            halt,
            failed: Default::default(),
            bpm: s.bpm,
            tenant,
        };
        Ok((thru, speaker))
    }
    /// Without an output, for tests of who is heard.
    #[cfg(test)]
    pub fn silent(line: &mut Line, s: &Session, voices: Vec<Voice>) -> Result<Self> {
        Ok(Self::new(line, s, voices, RATE)?.0)
    }
    pub fn voices(&self) -> &[Voice] {
        &self.voices
    }
    /// Let the input of a voice through, or not.
    pub fn gate(&self, voice: usize, on: bool) {
        if let Some(g) = self.gates.get(voice) {
            g.store(on, Relaxed);
        }
    }
    pub fn heard(&self, voice: usize) -> bool {
        self.gates.get(voice).is_some_and(|g| g.load(Relaxed))
    }
    /// Have everything that keeps to beats do so at the tempo where the song
    /// is. What rings goes on.
    pub fn pace(&mut self, bpm: Bpm) {
        if self.bpm != bpm {
            self.bpm = bpm;
            let _ = self.changes.send(News::Pace(bpm));
        }
    }
    /// Follow changes of the devices and the faders.
    pub fn follow(&mut self, s: &Session) -> Result<()> {
        for (i, v) in self.voices.iter().enumerate() {
            let own = alone(s, v.track)?;
            let old = &self.known[i];
            let same = own.tracks[0].lane == old.tracks[0].lane
                && own.time_same(old)
                && own.master == old.master;
            if !same {
                let _ = self.changes.send(News::Graph(i, graph(&own, self.tenant)?));
                let _ = self.changes.send(News::Pace(self.bpm));
                self.known[i] = own;
            }
        }
        Ok(())
    }
    pub fn failed(&self) -> bool {
        self.failed.failed.load(Relaxed)
    }
}
impl Drop for Thru {
    fn drop(&mut self) {
        self.stream.take();
        self.plug.take();
        self.halt.store(true, Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

fn run(
    mut drain: Drain,
    mut tx: Producer<Frame>,
    mut all: Vec<Channel>,
    news: mpsc::Receiver<News>,
    (rate, own): (u32, Rate),
    halt: Arc<AtomicBool>,
) {
    let width = drain.width;
    let step = 1. / own.of(FADE) as f32;
    // One converter for each two columns, as they come.
    let mut convert: Vec<Option<Resampler>> = (0..width.div_ceil(2))
        .map(|_| Resampler::new(rate, own.hz()))
        .collect();
    let mut heard = vec![];
    // Input at the rate of the timeline, by column.
    let mut waiting: Vec<Vec<f32>> = vec![Vec::with_capacity(BLOCK * 8); width];
    let mut out = [[0f32; 2]; BLOCK];
    let full = tx.buffer().capacity();
    while !halt.load(Relaxed) && !tx.is_abandoned() {
        for news in news.try_iter() {
            match news {
                News::Graph(i, new) => all[i].graph = new,
                News::Pace(bpm) => all.iter_mut().for_each(|c| c.graph.pace(bpm)),
            }
        }
        if !drain.take(BLOCK, &mut heard) {
            if drain.rx.is_abandoned() {
                break;
            }
            thread::sleep(Duration::from_micros(500));
            continue;
        }
        for frame in heard.chunks_exact(width) {
            for (k, pair) in frame.chunks(2).enumerate() {
                let two = [pair[0], *pair.last().unwrap_or(&0.)];
                let mut put = |x: Frame| {
                    for (c, x) in x.iter().enumerate().take(pair.len()) {
                        waiting[k * 2 + c].push(*x);
                    }
                };
                match &mut convert[k] {
                    None => put(two),
                    Some(r) => {
                        r.push(two);
                        while let Some(x) = r.pull() {
                            put(x);
                        }
                    }
                }
            }
        }
        while waiting[0].len() >= BLOCK {
            let mut mix = [[0f32; 2]; BLOCK];
            for c in &mut all {
                let goal = if c.gate.load(Relaxed) { 1. } else { 0. };
                if let Some(feed) = &mut c.graph.sources[0].outside {
                    for (i, y) in feed.iter_mut().enumerate() {
                        c.level += (goal - c.level).clamp(-step, step);
                        *y = c.columns.map(|k| waiting[k][i] * c.level);
                    }
                }
                match c.graph.block(&mut out) {
                    Ok(BLOCK) => {
                        for (y, x) in mix.iter_mut().zip(&out) {
                            y[0] += x[0];
                            y[1] += x[1];
                        }
                    }
                    // Twelve hours have passed, or a plug-in has stopped.
                    _ => c.gate.store(false, Relaxed),
                }
            }
            waiting.iter_mut().for_each(|w| drop(w.drain(..BLOCK)));
            // Both clocks may differ. What runs ahead is left out.
            if full - tx.slots() <= BLOCK * AHEAD {
                for f in mix {
                    let _ = tx.push(f);
                }
            }
        }
    }
}
