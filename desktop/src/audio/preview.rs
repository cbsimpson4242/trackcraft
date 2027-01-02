// SPDX-License-Identifier: GPL-3.0-or-later
//! Listening to something before it is chosen.
//!
//! What is heard is a small session of its own, mixed on a thread of its own.
//! It reaches the ears in one place only: [`Port::frame`], which the output
//! callback adds to what it plays. No mix knows of it, so it is in no export,
//! no stem and no take. On the shared device it joins the strand of
//! `io::Feed::Cue`, so it is heard where the user wants previews, with the
//! level, dim and mono of the speakers or headphones there.
//!
//! While the song plays the port is a part of its output, so that a preview can
//! begin exactly on a beat. Otherwise it has a place of its own on the device.
use crate::lang::say;
use super::{performance::Clock, *};
use session::launcher::{rounds::line_after, Quantum};
use std::sync::Mutex;

/// What is to be heard: a part of a session that belongs to nobody else.
pub struct Show {
    pub session: Session,
    pub from: u64,
    /// No more than this, in frames of the timeline.
    pub frames: u64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Phase {
    #[default]
    Idle,
    Preparing,
    Sounding,
    Ended,
    Failed(String),
}
/// Frames that a preview takes to fall silent when it is stopped.
const FADE: f32 = 256.;
/// A session with less than this part of a second left before a beat waits for
/// the next.
const AHEAD: u64 = 25;
/// Beats that are looked up ahead. They need not be equally far apart.
const BEATS: usize = 8;

/// One preview, as the output callback has it.
struct Guest {
    rx: Consumer<Frame>,
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    heard: Arc<AtomicU64>,
    /// The frame of the output it begins at.
    at: u64,
    /// The beats behind that, in case it is over, and how far apart they are
    /// from the last one on.
    later: [u64; BEATS],
    step: u64,
    fade: f32,
    begun: bool,
    over: bool,
}
impl Guest {
    /// Begin on a beat that is still to come at frame `at`.
    fn catch_up(&mut self, at: u64) {
        if self.at >= at || self.step == 0 {
            return;
        }
        let last = self.later[BEATS - 1];
        self.at = match self.later.iter().find(|b| **b >= at) {
            Some(next) => *next,
            None => last + (at - last).div_ceil(self.step) * self.step,
        };
    }
    fn frame(&mut self, at: u64) -> Frame {
        if self.over || at < self.at && !self.stop.load(Relaxed) {
            return [0.; 2];
        }
        if self.stop.load(Relaxed) {
            self.fade -= 1. / FADE;
            if self.fade <= 0. || !self.begun {
                self.over = true;
                return [0.; 2];
            }
        }
        self.begun = true;
        match self.rx.pop() {
            Ok(frame) => {
                self.heard.fetch_add(1, Relaxed);
                frame.map(|x| x * self.fade)
            }
            Err(_) => {
                self.over = self.rx.is_abandoned() && self.rx.is_empty();
                [0.; 2]
            }
        }
    }
}
/// The one place where previews are heard.
pub(super) struct Port {
    door: Consumer<Box<Guest>>,
    spent: Producer<Box<Guest>>,
    now: Option<Box<Guest>>,
    level: Arc<AtomicU32>,
    gain: f32,
}
impl Port {
    /// Before every block, with the number of its first frame.
    pub fn drain(&mut self, at: u64) {
        if self.now.as_ref().is_some_and(|g| g.over) && !self.spent.is_full() {
            // Memory is freed on the other side.
            let old = self.now.take().expect("a guest");
            old.ended.store(true, Relaxed);
            let _ = self.spent.push(old);
        }
        if self.now.is_none() {
            self.now = self.door.pop().ok();
            if let Some(g) = &mut self.now {
                self.gain = f32::from_bits(self.level.load(Relaxed));
                g.catch_up(at);
            }
        }
    }
    /// The output counts its frames in another way from here on. What waits for
    /// a beat does so at the place where that was.
    pub fn recount(&mut self, was: u64, is: u64) {
        let there = |at: u64| at.saturating_sub(was) + is;
        if let Some(g) = &mut self.now {
            g.at = there(g.at);
            g.later = g.later.map(there);
        }
    }
    /// Wait for so many frames of what sounds now. A test asks for them faster
    /// than any output.
    #[cfg(test)]
    pub fn waits(&self, frames: usize) {
        let begun = std::time::Instant::now();
        while let Some(g) = self.now.as_ref().filter(|g| !g.over) {
            if g.rx.slots() >= frames || g.rx.is_abandoned() {
                return;
            }
            assert!(begun.elapsed() < Duration::from_secs(20), "never filled");
            thread::sleep(Duration::from_micros(50));
        }
    }
    pub fn frame(&mut self, at: u64) -> Frame {
        let Some(g) = &mut self.now else {
            return [0.; 2];
        };
        let level = f32::from_bits(self.level.load(Relaxed));
        self.gain = super::modular::dsp::flush(self.gain + (level - self.gain) * 0.004);
        g.frame(at).map(|x| x * self.gain)
    }
}
struct Act {
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    heard: Arc<AtomicU64>,
    phase: Arc<Mutex<Phase>>,
}
/// The other side of a port, for the thread that draws.
pub struct Booth {
    rate: u32,
    door: Arc<Mutex<Producer<Box<Guest>>>>,
    spent: Consumer<Box<Guest>>,
    level: Arc<AtomicU32>,
    now: Option<Act>,
    /// Its place on the device. None while it belongs to the output of a song.
    plug: Option<(io::rig::Plug, Arc<Stats>)>,
}
impl Booth {
    pub(super) fn pair(rate: u32) -> (Self, Port) {
        let (tx, door) = RingBuffer::new(16);
        let (spent, freed) = RingBuffer::new(16);
        let level = Arc::new(AtomicU32::new(1f32.to_bits()));
        let booth = Self {
            rate,
            door: Arc::new(Mutex::new(tx)),
            spent: freed,
            level: level.clone(),
            now: None,
            plug: None,
        };
        let port = Port {
            door,
            spent,
            now: None,
            level,
            gain: 1.,
        };
        (booth, port)
    }
    /// On a shared device, while no song plays.
    pub fn through(rig: &io::Rig) -> Result<Self> {
        let (mut booth, port) = Self::pair(rig.output()?.rate);
        // Nothing comes out of the queue, only the preview is heard.
        let (_, rx) = RingBuffer::new(1);
        let mut speaker = Speaker::new(rx, Default::default(), 1);
        speaker.guest = Some(port);
        let stats = speaker.stats.clone();
        let plug = rig.play(speaker, vec![io::Feed::Cue], false, vec![])?;
        booth.plug = Some((plug, stats));
        Ok(booth)
    }
    /// Up to 2, which is 6 dB more.
    pub fn level(&self, gain: f32) {
        self.level.store(gain.clamp(0., 2.).to_bits(), Relaxed);
    }
    /// Hear this in place of what sounds now. It is made on another thread, and
    /// begins on the next beat of a song whose clock is given.
    pub fn hear(
        &mut self,
        make: impl FnOnce() -> Result<Show> + Send + 'static,
        song: Option<Clock>,
    ) {
        self.stop();
        let act = Act {
            stop: Default::default(),
            ended: Default::default(),
            heard: Default::default(),
            phase: Arc::new(Mutex::new(Phase::Preparing)),
        };
        let (stop, phase) = (act.stop.clone(), act.phase.clone());
        let (ended, heard) = (act.ended.clone(), act.heard.clone());
        let (rate, door) = (self.rate, self.door.clone());
        self.now = Some(act);
        thread::spawn(move || {
            let tell = |p: Phase| {
                if let Ok(mut phase) = phase.lock() {
                    *phase = p;
                }
            };
            let queue = 4096 * speed(rate);
            let (tx, rx) = RingBuffer::new(queue);
            let halt = stop.clone();
            let enter = || {
                let (at, later, step) = song.map_or((0, [0; BEATS], 0), |c| beat(&c));
                let guest = Box::new(Guest {
                    rx,
                    stop: stop.clone(),
                    ended,
                    heard,
                    at,
                    later,
                    step,
                    fade: 1.,
                    begun: false,
                    over: false,
                });
                tell(Phase::Sounding);
                let sent = door.lock().is_ok_and(|mut d| d.push(guest).is_ok());
                ensure!(sent, "The audio output does not answer");
                Ok(())
            };
            let done = make().and_then(|show| render(&show, rate, queue, tx, &halt, enter));
            if let Err(e) = done {
                tell(Phase::Failed(format!("{e:#}")));
            }
        });
    }
    /// Fall silent. Nobody waits for it.
    pub fn stop(&mut self) {
        while self.spent.pop().is_ok() {}
        if let Some(act) = self.now.take() {
            act.stop.store(true, Relaxed);
        }
    }
    pub fn phase(&self) -> Phase {
        let Some(act) = &self.now else {
            return Phase::Idle;
        };
        if self.lost() {
            return Phase::Failed(say("The audio output was interrupted").into());
        }
        let phase = act.phase.lock().map(|p| p.clone()).unwrap_or_default();
        match act.ended.load(Relaxed) && phase == Phase::Sounding {
            true => Phase::Ended,
            false => phase,
        }
    }
    /// The device that it had a place on is gone.
    pub fn lost(&self) -> bool {
        let lost = |p: &(io::rig::Plug, Arc<Stats>)| p.1.failed.load(Relaxed);
        self.plug.as_ref().is_some_and(lost)
    }
    /// How much of it was heard, in seconds.
    pub fn heard(&self) -> f64 {
        let act = self.now.as_ref();
        act.map_or(0., |a| a.heard.load(Relaxed) as f64 / f64::from(self.rate))
    }
}
impl Drop for Booth {
    fn drop(&mut self) {
        self.stop();
    }
}
/// The next beat of a song, those that follow it, and how far apart they are
/// after the last, in frames of the output. The map of the song has them, so
/// that they are right while its tempo or meter changes.
fn beat(c: &Clock) -> (u64, [u64; BEATS], u64) {
    let played = c.performed();
    let from = played.max(c.start) + if played < c.start { 0 } else { Rate::FILE.u64() / AHEAD };
    let next = |from| line_after(&c.sections, c.lap, from, Quantum::Quarter);
    let mut at = match played < c.start {
        // The song is still being counted in.
        true => c.start,
        false => next(from),
    };
    let first = c.output_frame(at);
    let mut step = 1;
    let later = std::array::from_fn(|_| {
        let before = at;
        at = next(before + 1);
        step = c
            .output_frame(at)
            .saturating_sub(c.output_frame(before))
            .max(1);
        c.output_frame(at)
    });
    (first, later, step)
}
fn render(
    show: &Show,
    rate: u32,
    queue: usize,
    mut tx: Producer<Frame>,
    stop: &AtomicBool,
    enter: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let s = show.session.at_own();
    let own = s.rate;
    let mut graph = Graph::new(&s, own.long(show.from), false)?;
    // What is stretched is made as it goes. Nobody here waits for a deadline, so
    // all of it is as it should be.
    graph.play_live(&Default::default())?;
    let frames = own.long(show.from + show.frames) - own.long(show.from);
    let mut convert = Resampler::new(own.hz(), rate);
    let end = own.long(2400);
    let room = convert.as_ref().map_or(BLOCK, |r| r.most(BLOCK));
    let mut enter = Some(enter);
    let mut buf = [[0.; 2]; BLOCK];
    let mut left = frames;
    loop {
        if stop.load(Relaxed) || tx.is_abandoned() {
            return Ok(());
        }
        if tx.slots() < room {
            thread::sleep(Duration::from_millis(1));
            continue;
        }
        let n = graph.step(&mut buf)?.min(left as usize);
        // It is cut off gently.
        for (i, f) in buf[..n].iter_mut().enumerate() {
            let rest = left - i as u64;
            if rest < end && frames > end {
                *f = f.map(|x| x * rest as f32 / end as f32);
            }
        }
        left -= n as u64;
        let last = n < BLOCK || left == 0;
        match &mut convert {
            Some(convert) => {
                for &frame in &buf[..n] {
                    convert.push(frame);
                    while let Some(frame) = convert.pull() {
                        let _ = tx.push(frame);
                    }
                }
                if last {
                    while let Some(frame) = convert.flush() {
                        while tx.is_full() && !tx.is_abandoned() && !stop.load(Relaxed) {
                            if let Some(enter) = enter.take() {
                                enter()?;
                            }
                            thread::sleep(Duration::from_millis(1));
                        }
                        let _ = tx.push(frame);
                    }
                }
            }
            None => {
                for &frame in &buf[..n] {
                    let _ = tx.push(frame);
                }
            }
        }
        if tx.slots() <= queue / 2 || last {
            if let Some(enter) = enter.take() {
                enter()?;
            }
        }
        if last {
            return Ok(());
        }
    }
}
#[cfg(test)]
#[path = "preview/tests.rs"]
mod tests;
