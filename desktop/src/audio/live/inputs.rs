// SPDX-License-Identifier: GPL-3.0-or-later
//! Inputs of the device that are listened to.
//!
//! The input writes what it hears into a queue, and the callback that plays
//! takes it out and gives it to the tracks of the live part, where it goes the
//! way that a clip of audio would: through the devices, the strip, the sends,
//! the buses and the master, and to everybody who listens to any of these.
//! Nothing of this touches what is recorded, which has a queue of its own.
//!
//! What came in by the time of a callback is heard in that one, so an input is
//! heard at most one block of the device after it came. The two halves of a
//! device may take turns in any order, and two devices have clocks of their
//! own. So the first callbacks only watch how things come in, and nothing is
//! heard of them. Later a block that came too late leaves a gap with soft ends,
//! and from then on there is a block more in the queue. Once there has been
//! more than is ever needed for a while, that much is left out, with one end
//! faded over into the other. Both are counted.
use super::{board::Line as Way, hands::Hand};
use crate::{
    audio::{
        resample::Resampler,
        takes::{Drain, Line},
        Frame, Source, BLOCK,
    },
    session::Rate,
};
use anyhow::{ensure, Result};
use std::sync::{
    atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::Relaxed},
    Arc,
};

/// How long a change of a gate takes, in frames at the rate of files.
const FADE: usize = 240;
/// The same for the ends of a gap.
const EDGE: usize = 64;
/// Callbacks that only watch.
const WATCH: u32 = 16;
/// Callbacks after which something that was never needed is left out.
const SPAN: u32 = 256;

/// A track that listens to an input: its number in the project, and the
/// channels that it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub track: u16,
    pub picks: Vec<usize>,
}
/// What both sides can look at.
#[derive(Default)]
pub struct State {
    /// Blocks that came too late, and how often something was left out.
    pub missed: AtomicU64,
    pub skipped: AtomicU64,
    /// Frames of the timeline that the last callback had waiting when it
    /// began, or less than nothing as long as none has.
    pub waits: AtomicI64,
}
/// What the window tells the callback about inputs.
pub(in crate::audio) enum Order {
    /// Listen to these, in place of any before.
    Open(Box<Inputs>),
    /// Other tracks listen to the same.
    Feeds(Box<Feeds>),
    Close,
}
/// A box of its own, which the callback only swaps.
pub(in crate::audio) struct Feeds(Vec<Feed>);
struct Feed {
    track: u16,
    /// Where its two sides are in the queue.
    columns: [usize; 2],
    gate: Arc<AtomicBool>,
    level: f32,
}
pub(in crate::audio) struct Inputs {
    drain: Drain,
    /// One converter for each two columns, as they come.
    convert: Vec<Option<Resampler>>,
    heard: Vec<f32>,
    /// What came in, at the rate of the timeline, by column.
    waiting: Vec<Vec<f32>>,
    feeds: Box<Feeds>,
    state: Arc<State>,
    /// Loudness that a gate gets to in a frame.
    step: f32,
    edge: usize,
    /// Callbacks so far, and the least that one of the last has left over.
    calls: u32,
    least: usize,
    /// This callback has nothing.
    dry: bool,
    /// The last frame by column, and how loud it still is while there is none.
    last: Vec<f32>,
    fade: f32,
    /// Frames until what comes after a gap is there in full.
    rise: usize,
    /// So many frames are left out next.
    skip: usize,
}
impl Inputs {
    pub fn new(
        drain: Drain,
        (rate, own): (u32, Rate),
        width: usize,
        feeds: Box<Feeds>,
        state: Arc<State>,
    ) -> Self {
        // Nothing may be asked of the system later. A second is far more than
        // ever waits.
        let room = own.usize();
        Self {
            drain,
            convert: (0..width.div_ceil(2))
                .map(|_| Resampler::new(rate, own.hz()))
                .collect(),
            heard: Vec::with_capacity(BLOCK * width),
            // A copy of an empty list would have no room.
            waiting: (0..width).map(|_| Vec::with_capacity(room)).collect(),
            feeds,
            state,
            step: 1. / own.of(FADE) as f32,
            edge: own.of(EDGE),
            calls: 0,
            least: usize::MAX,
            dry: true,
            last: vec![0.; width],
            fade: 0.,
            rise: 0,
            skip: 0,
        }
    }
    /// Other tracks listen from now on. Who did so before goes on as loud as it
    /// was. Gives back what has to be taken apart somewhere else.
    pub fn follow(&mut self, mut feeds: Box<Feeds>) -> Box<Feeds> {
        for f in &mut feeds.0 {
            let mut old = self.feeds.0.iter();
            let same = |o: &&Feed| (o.track, o.columns) == (f.track, f.columns);
            f.level = old.find(same).map_or(0., |o| o.level);
        }
        std::mem::replace(&mut self.feeds, feeds)
    }
    fn have(&self) -> usize {
        self.waiting.first().map_or(0, Vec::len)
    }
    /// So much may wait before no more is taken.
    fn room(&self) -> usize {
        self.waiting[0].capacity() - BLOCK * 8
    }
    /// Take what has come.
    fn fill(&mut self) {
        let width = self.waiting.len();
        while self.have() < self.room() && self.drain.take(BLOCK, &mut self.heard) {
            for frame in self.heard.chunks_exact(width) {
                for (k, pair) in frame.chunks(2).enumerate() {
                    let waiting = &mut self.waiting[k * 2..][..pair.len()];
                    let mut put = |x: Frame| {
                        for (to, x) in waiting.iter_mut().zip(x) {
                            to.push(x);
                        }
                    };
                    let two = [pair[0], pair[pair.len() - 1]];
                    match &mut self.convert[k] {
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
        }
    }
    fn drop_first(&mut self, n: usize) {
        for w in &mut self.waiting {
            w.drain(..n.min(w.len()));
        }
    }
    /// The device asks for so many frames of the timeline.
    pub fn call(&mut self, need: usize) {
        self.fill();
        self.calls += 1;
        let watches = self.calls <= WATCH;
        // An input that began long before has more than there is room for. None
        // of that is ever heard, so it makes room for what comes after it.
        while watches && self.have() >= self.room().max(need + 1) {
            self.drop_first(self.have() - need);
            self.fill();
        }
        let have = self.have();
        let was = std::mem::replace(&mut self.dry, have < need);
        if self.dry {
            if !watches && !was {
                self.state.missed.fetch_add(1, Relaxed);
                self.fade = 1.;
            }
            self.least = usize::MAX;
            return;
        }
        if was && !watches {
            self.rise = self.edge;
        }
        if self.calls == WATCH / 2 {
            // The first one finds what had gathered by then, and what had no
            // room is told only after that.
            self.least = usize::MAX;
        }
        let left = have - need;
        self.least = self.least.min(left);
        self.state.waits.store(have as i64, Relaxed);
        if self.calls == WATCH {
            // Whatever was there before is left out while nobody hears it.
            self.drop_first(self.least.min(left));
            self.least = usize::MAX;
        } else if !watches && self.calls.is_multiple_of(SPAN) {
            // A quarter of a block stays, for clocks that go a little apart.
            if self.least >= need.max(self.edge * 2) && self.least < usize::MAX {
                self.skip = self.least - need / 4;
                self.state.skipped.fetch_add(1, Relaxed);
            }
            self.least = usize::MAX;
        }
    }
    /// Give the tracks their next `n` frames.
    pub fn feed(&mut self, n: usize, hands: &[(usize, Hand)], sources: &mut [Source]) {
        let mut all = [[0f32; BLOCK]; 2];
        let short = self.dry || self.have() < n + self.skip;
        let fade = (self.fade, self.rise);
        for f in &mut self.feeds.0 {
            (self.fade, self.rise) = fade;
            for (to, &k) in all.iter_mut().zip(&f.columns) {
                let to = &mut to[..n];
                (self.fade, self.rise) = fade;
                if short {
                    for y in to {
                        self.fade = (self.fade - 1. / self.edge as f32).max(0.);
                        *y = self.last[k] * self.fade;
                    }
                    continue;
                }
                let w = &self.waiting[k];
                to.copy_from_slice(&w[self.skip..][..n]);
                if self.skip > 0 {
                    for (i, y) in to.iter_mut().enumerate().take(self.edge) {
                        let x = (i + 1) as f32 / self.edge as f32;
                        *y = w[i] + (*y - w[i]) * x;
                    }
                }
                for y in to.iter_mut().take(self.rise) {
                    *y *= 1. - self.rise as f32 / self.edge as f32;
                    self.rise -= 1;
                }
            }
            let on = f.gate.load(Relaxed) && self.calls > WATCH;
            let goal = if on { 1. } else { 0. };
            let at = hands.iter().find(|h| h.1.track == f.track);
            let out = at.and_then(|h| sources.get_mut(h.0)?.outside.as_mut());
            let Some(out) = out else {
                // Its track is on the way to the live part.
                f.level = 0.;
                continue;
            };
            out.on = on || f.level > 0.;
            out.at = 0;
            if !out.on {
                continue;
            }
            for (i, y) in out.pcm[..n].iter_mut().enumerate() {
                f.level += (goal - f.level).clamp(-self.step, self.step);
                *y = [all[0][i] * f.level, all[1][i] * f.level];
            }
        }
        if !short {
            let end = self.skip + n;
            for (last, w) in self.last.iter_mut().zip(&self.waiting) {
                *last = w[end - 1];
            }
            self.skip = 0;
            self.drop_first(end);
        }
    }
}

/// The window's end of it.
pub struct Listening {
    to: Way,
    width: usize,
    voices: Vec<Voice>,
    gates: Vec<Arc<AtomicBool>>,
    pub state: Arc<State>,
}
impl Listening {
    /// Have these tracks listen to an open input, in what is played at the other
    /// end of `to`, by an engine that runs at the rate `own`.
    pub fn open(line: &mut Line, to: Way, own: Rate, voices: Vec<Voice>) -> Result<Self> {
        ensure!(to.open(), "Nothing is played live");
        let width = line.channels.max(1);
        // Every channel comes along, so that more tracks can listen to others
        // without a gap.
        let drain = line.listen((0..width).collect())?;
        let mut all = Self {
            to,
            width,
            voices: vec![],
            gates: vec![],
            state: Default::default(),
        };
        let feeds = all.feeds(voices);
        let (rates, state) = ((line.rate, own), all.state.clone());
        let inputs = Inputs::new(drain, rates, width, feeds, state);
        let sent = all.to.listen(Order::Open(Box::new(inputs)));
        ensure!(sent, "The audio output does not answer");
        Ok(all)
    }
    fn feeds(&mut self, voices: Vec<Voice>) -> Box<Feeds> {
        let gate = |v: &Voice| {
            let old = self.voices.iter().position(|o| o == v);
            old.map_or_else(Default::default, |k| self.gates[k].clone())
        };
        let gates: Vec<Arc<AtomicBool>> = voices.iter().map(gate).collect();
        let side = |c: Option<&usize>| c.copied().unwrap_or(0).min(self.width - 1);
        let feeds = voices.iter().zip(&gates).map(|(v, gate)| Feed {
            track: v.track,
            columns: [side(v.picks.first()), side(v.picks.last())],
            gate: gate.clone(),
            level: 0.,
        });
        let feeds = Box::new(Feeds(feeds.collect()));
        (self.voices, self.gates) = (voices, gates);
        feeds
    }
    /// Whether what it gives to is at the other end of this.
    pub fn serves(&self, to: &Way) -> bool {
        self.to.same(to) && to.open()
    }
    #[cfg(test)]
    pub fn voices(&self) -> &[Voice] {
        &self.voices
    }
    /// Other tracks listen from now on.
    pub fn follow(&mut self, voices: Vec<Voice>) {
        if self.voices != voices {
            let feeds = self.feeds(voices);
            self.to.listen(Order::Feeds(feeds));
        }
    }
    /// Let the input of a voice through, or not.
    pub fn gate(&self, voice: usize, on: bool) {
        if let Some(g) = self.gates.get(voice) {
            g.store(on, Relaxed);
        }
    }
    /// Whether it is let through.
    #[cfg(test)]
    pub fn heard(&self, voice: usize) -> bool {
        self.gates.get(voice).is_some_and(|g| g.load(Relaxed))
    }
}
impl Drop for Listening {
    fn drop(&mut self) {
        self.to.listen(Order::Close);
    }
}

/// What comes in from outside for a track, in the frames of one step.
pub(in crate::audio) struct Outside {
    pub pcm: [Frame; BLOCK],
    /// How much of it the track has taken.
    at: usize,
    pub on: bool,
    /// It comes in behind what plays the notes, as clips of audio do there.
    pub behind: bool,
}
impl Outside {
    pub fn new(behind: bool) -> Box<Self> {
        Box::new(Self {
            pcm: [[0.; 2]; BLOCK],
            at: 0,
            on: false,
            behind,
        })
    }
    /// Add the next frames of it.
    pub fn add(&mut self, dst: &mut [f32]) {
        let n = dst.len() / 2;
        let from = self.pcm[self.at.min(BLOCK)..].as_flattened();
        dst.iter_mut().zip(from).for_each(|(y, x)| *y += x);
        self.at += n;
    }
}
