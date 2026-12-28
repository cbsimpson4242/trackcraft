// SPDX-License-Identifier: GPL-3.0-or-later
//! MIDI clock, both ways, and pad lights on the selected duplex MIDI port.
//!
//! Sending has a thread of its own. The audio callback only notes how many
//! frames it has consumed and when. From those notes the thread keeps a smooth
//! estimate of the audio clock, works out when each tick, transport message
//! and light change is due, and sleeps until then. Nothing waits for a screen
//! refresh, so the spacing of ticks does not depend on the frame rate.
//!
//! Following another device's clock is a separate, optional mode: its start,
//! stop and song position move the transport, and its smoothed tempo sets the
//! project's. From then on playback runs a very little faster or slower to
//! stay with it, so that it is not started again for the drift of two clocks.
use super::*;
use crate::session::{launcher::Lap, tempo, Beat};
use audio::performance::{Clock, Waiting};
use std::{
    collections::VecDeque,
    io::Write,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

#[allow(dead_code)] // Not used by the program so far.
#[path = "sync/code.rs"]
mod code;
#[allow(dead_code)] // Not used by the program so far.
#[path = "sync/filter.rs"]
mod filter;
#[allow(dead_code)] // Not used by the program so far.
#[path = "sync/member.rs"]
mod member;
#[allow(dead_code)] // Not used by the program so far.
#[path = "sync/net.rs"]
mod net;
#[allow(dead_code)] // Not used by the program so far.
#[path = "sync/wire.rs"]
mod wire;

/// Ticks in a quarter note, and in the sixteenths song positions count.
const PPQN: f64 = 24.;
const PER_STEP: u64 = 6;
/// Scenes with a light on the controller.
const LIGHTS: usize = 16;

/// Beats from the start of the song to a timeline frame, and back.
use crate::session::tempo::{beat as beats, place as frame_of};

/// The audio clock seen through its callbacks. They come in blocks and a
/// little late now and then, so a second-order loop follows their average.
pub(super) struct Glide {
    frame: f64,
    /// Seconds after `base` when that frame was due.
    at: f64,
    base: Instant,
    per_frame: f64,
    began: Instant,
    heard: Instant,
}
impl Glide {
    const NOMINAL: f64 = 1. / RATE as f64;
    pub fn new(frame: f64, at: Instant) -> Self {
        Self {
            frame,
            at: 0.,
            base: at,
            per_frame: Self::NOMINAL,
            began: at,
            heard: at,
        }
    }
    pub fn update(&mut self, frame: f64, at: Instant) {
        let n = frame - self.frame;
        if n == 0. {
            return;
        }
        let seen = at.saturating_duration_since(self.base).as_secs_f64();
        let step = n * self.per_frame;
        let error = seen - (self.at + step);
        self.heard = at;
        if n < 0. || error.abs() > 0.05 {
            // An underrun or another start. Nothing old applies any more.
            *self = Self::new(frame, at);
            return;
        }
        // Wide at first to find the phase, then narrow to hold it.
        let settled = at.saturating_duration_since(self.began).as_secs_f64();
        let width = if settled < 1. { 1. } else { 0.1 };
        let w = (std::f64::consts::TAU * width * step).min(0.5);
        self.at += step + std::f64::consts::SQRT_2 * w * error;
        self.frame = frame;
        let rate = self.per_frame + w * w * error / n;
        self.per_frame = rate.clamp(Self::NOMINAL * 0.99, Self::NOMINAL * 1.01);
    }
    pub fn when(&self, frame: f64) -> Instant {
        let t = self.at + (frame - self.frame) * self.per_frame;
        self.base + Duration::from_secs_f64(t.max(0.))
    }
    /// The frame that is due at some moment.
    pub fn frame_at(&self, at: Instant) -> f64 {
        let t = at.saturating_duration_since(self.base).as_secs_f64();
        self.frame + (t - self.at) / self.per_frame
    }
    /// The device still asks for audio.
    pub fn alive(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.heard).as_millis() < 250
    }
}

/// Everything there is to send for one playback, in order of its frames.
struct Score {
    map: Arc<[Section]>,
    lap: Option<Lap>,
    /// How far the performance is ahead of the timeline, and its next tick.
    lap_start: f64,
    tick: u64,
    /// The receiver has been told where the music is.
    located: bool,
    /// Playing slots by track, and the lights they add up to.
    playing: Vec<Option<usize>>,
    lit: u16,
    waiting: Waiting,
}
/// Up to eight bytes that belong together, and the frame they are due.
type Due = (f64, Vec<u8>);
impl Score {
    fn new(map: Arc<[Section]>, lap: Option<Lap>, from: f64) -> Self {
        let whole = from.max(0.) as u64;
        let lap_start = lap.map_or(0., |lap| (whole - lap.timeline(whole)) as f64);
        Self {
            tick: Self::first(&map, from - lap_start),
            map,
            lap,
            lap_start,
            located: false,
            playing: vec![],
            lit: 0,
            waiting: Waiting::default(),
        }
    }
    /// Song positions name sixteenths. Mid-song the first one that is still to
    /// come starts the receiver, together with its own tick.
    fn first(map: &[Section], frame: f64) -> u64 {
        let at = beats(map, frame) * PPQN;
        (at / PER_STEP as f64 - 1e-6).ceil().max(0.) as u64 * PER_STEP
    }
    fn next_tick(&mut self) -> f64 {
        let frame = frame_of(&self.map, self.tick as f64 / PPQN);
        match self.lap {
            Some(lap) if frame >= lap.to as f64 - 0.5 => {
                // Round the loop. The receiver starts over with its beginning.
                self.lap_start += lap.len() as f64;
                let tick = Self::first(&self.map, lap.from as f64);
                (self.tick, self.located) = (tick, false);
                // A loop between two sixteenths has no tick of its own.
                let frame = frame_of(&self.map, tick as f64 / PPQN);
                self.lap_start + frame.min(lap.to as f64 - 1.)
            }
            _ => self.lap_start + frame,
        }
    }
    /// The next message. Light changes go with the clips that cause them.
    fn next(&mut self) -> Due {
        let at = self.next_tick();
        if let Some(e) = self.waiting.iter().next().filter(|e| e.frame as f64 <= at) {
            return (e.frame as f64, vec![]);
        }
        let mut out = vec![];
        if !self.located {
            if self.tick == 0 {
                if self.lap_start > 0. {
                    out.extend([0xfc, 0xf2, 0, 0, 0xfb]);
                } else {
                    out.push(0xfa);
                }
            } else {
                let step = (self.tick / PER_STEP).min(16383);
                if self.lap_start > 0. {
                    out.push(0xfc);
                }
                out.extend([0xf2, (step & 127) as u8, (step >> 7) as u8, 0xfb]);
            }
        }
        out.push(0xf8);
        (at, out)
    }
    /// The message returned by `next` is out. Returns light changes instead,
    /// if that is what it was.
    fn done(&mut self, due: &Due) -> Vec<u8> {
        if !due.1.is_empty() {
            self.located = true;
            self.tick += 1;
            return vec![];
        }
        for e in self.waiting.take(due.0 as u64 + 1) {
            if self.playing.len() <= e.track {
                self.playing.resize(e.track + 1, None);
            }
            self.playing[e.track] = e.slot;
        }
        let shown = self.playing.iter().flatten().filter(|&&j| j < LIGHTS);
        let lit = shown.fold(0u16, |mask, &j| mask | 1 << j);
        let out = lights(self.lit, lit);
        self.lit = lit;
        out
    }
}
fn lights(old: u16, new: u16) -> Vec<u8> {
    (0..LIGHTS as u8)
        .filter(|i| (old ^ new) & (1 << i) != 0)
        .flat_map(|i| [0xbf, 16 + i, if new & (1 << i) != 0 { 127 } else { 0 }])
        .collect()
}

enum Order {
    Play(Clock),
    Stop,
}
/// The sending side.
#[derive(Default)]
pub(super) struct Sync {
    orders: Option<mpsc::Sender<Order>>,
    worker: Option<JoinHandle<()>>,
    failed: Arc<Mutex<Option<String>>>,
    pub(super) follower: Option<Follower>,
}
impl Sync {
    pub fn enabled(&self) -> bool {
        self.orders.is_some()
    }
    pub fn open(&mut self, port: impl Write + Send + 'static) -> Result<()> {
        self.disconnect();
        let (tx, rx) = mpsc::channel();
        let failed = self.failed.clone();
        let run = move || {
            if let Err(e) = send(port, &rx) {
                *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string());
            }
        };
        let thread = std::thread::Builder::new().name("midi-clock".into());
        self.worker = Some(thread.spawn(run)?);
        self.orders = Some(tx);
        Ok(())
    }
    /// The transport runs. Harmless while nothing is sent.
    pub fn play(&self, clock: Clock) {
        if let Some(tx) = &self.orders {
            let _ = tx.send(Order::Play(clock));
        }
    }
    pub fn stop(&mut self) {
        if let Some(tx) = &self.orders {
            let _ = tx.send(Order::Stop);
        }
    }
    pub fn disconnect(&mut self) {
        // The worker stops the receiver and puts out its lights first.
        self.orders = None;
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
impl Drop for Sync {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Wait for a moment, or for an order that comes sooner.
fn send(mut port: impl Write, orders: &mpsc::Receiver<Order>) -> Result<()> {
    /// How often to look at the audio clock between two messages.
    const POLL: Duration = Duration::from_millis(2);
    let mut now: Option<(Clock, Option<(Glide, Score)>)> = None;
    loop {
        let order = match &mut now {
            None => match orders.recv() {
                Ok(order) => Some(order),
                Err(_) => return Ok(()),
            },
            Some((clock, state)) => {
                if let Some((frame, at)) = clock.read() {
                    let (glide, score) = state.get_or_insert_with(|| {
                        let from = Glide::new(frame, at);
                        (from, Score::new(clock.sections.clone(), clock.lap, frame))
                    });
                    glide.update(frame, at);
                    for e in clock.board.drain() {
                        score.waiting.push(e);
                    }
                }
                let mut wait = POLL;
                if let Some((glide, score)) = state {
                    let moment = Instant::now();
                    // A device that stopped asking has stopped the music.
                    let alive = moment.saturating_duration_since(glide.heard).as_millis() < 250;
                    let due = score.next();
                    let at = glide.when(due.0);
                    if alive && at <= moment {
                        let late = score.done(&due);
                        port.write_all(if due.1.is_empty() { &late } else { &due.1 })?;
                        port.flush()?;
                        continue;
                    }
                    if alive {
                        wait = wait.min(at - moment);
                    }
                }
                match orders.recv_timeout(wait) {
                    Ok(order) => Some(order),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(_) => Some(Order::Stop),
                }
            }
        };
        let Some(order) = order else { continue };
        if let Some((_, Some((_, score)))) = now.take() {
            let mut out = if score.located { vec![0xfc] } else { vec![] };
            out.extend(lights(score.lit, 0));
            port.write_all(&out)?;
            port.flush()?;
        }
        if let Order::Play(clock) = order {
            now = Some((clock, None));
        }
    }
}

// ------------------------------------------------------- following a clock

/// What another device wants the transport to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Cue {
    /// Play from this many beats into the song.
    Play(f64),
    Stop,
}
/// The state of another device, from its messages and their times.
#[derive(Default)]
pub(super) struct Follower {
    ticks: VecDeque<Instant>,
    /// Ticks in a row that do not fit the tempo so far.
    odd: usize,
    /// The last tempo there was enough history for.
    steady: Option<f64>,
    /// Smoothed distance in seconds that this transport is ahead by.
    off: Option<f64>,
    running: bool,
    /// Ticks since the song's start that the last tick stands for. The first
    /// tick after a start is the beat itself.
    count: u64,
    fresh: bool,
    /// Seconds that starting the transport takes, learned as it is done.
    pub lag: f64,
    pub tries: u8,
    pub checked: Option<Instant>,
}
impl Follower {
    /// Eight beats of history give the tempo two decimals. When it changes,
    /// only the last half beat is kept.
    const HISTORY: usize = 193;
    const RECENT: usize = 12;
    pub fn feed(&mut self, at: Instant, beat: Beat) -> Option<Cue> {
        match beat {
            // Time code is not followed yet.
            Beat::Quarter(_) | Beat::Code(_) => None,
            Beat::Position(step) => {
                self.count = step as u64 * PER_STEP;
                self.fresh = true;
                None
            }
            Beat::Start => {
                (self.count, self.fresh, self.running) = (0, true, true);
                None
            }
            Beat::Continue => {
                self.running = true;
                None
            }
            Beat::Stop => {
                // A position may follow. Until then it waits where it is.
                let was = std::mem::take(&mut self.running);
                if was && !self.fresh {
                    self.count += 1;
                    self.fresh = true;
                }
                was.then_some(Cue::Stop)
            }
            Beat::Tick => {
                self.time(at);
                if !self.running {
                    return None;
                }
                if std::mem::take(&mut self.fresh) {
                    return Some(Cue::Play(self.count as f64 / PPQN));
                }
                self.count += 1;
                None
            }
        }
    }
    fn time(&mut self, at: Instant) {
        if let (Some(period), Some(last)) = (self.period(), self.ticks.back()) {
            let gap = at.saturating_duration_since(*last).as_secs_f64();
            // One late reading is noise. Several are another tempo.
            self.odd = if (gap / period - 1.).abs() > 0.25 {
                self.odd + 1
            } else {
                0
            };
            if self.odd > 3 || gap > 1. {
                self.ticks.clear();
                (self.odd, self.steady) = (0, None);
            }
        }
        if self.ticks.len() == Self::HISTORY {
            self.ticks.pop_front();
        }
        self.ticks.push_back(at);
        if self.turned() {
            self.ticks.drain(..self.ticks.len() - Self::RECENT);
        }
        if self.ticks.len() > PPQN as usize {
            self.steady = self.period().map(|p| 60. / PPQN / p);
        }
    }
    /// Seconds of a tick since the first one in the history.
    fn second(&self, i: usize) -> f64 {
        let since = self.ticks[i].saturating_duration_since(self.ticks[0]);
        since.as_secs_f64()
    }
    /// Whether the last ticks have left the line of those before them.
    fn turned(&self) -> bool {
        let n = self.ticks.len().saturating_sub(Self::RECENT);
        if n < PPQN as usize {
            return false;
        }
        let Some((last, slope)) = self.line(n) else {
            return false;
        };
        let miss = |i: usize| self.second(i) - (last + slope * (i as f64 - (n - 1) as f64));
        let noise = (0..n).map(|i| miss(i).powi(2)).sum::<f64>() / n as f64;
        let recent = (n..n + Self::RECENT).map(miss).sum::<f64>() / Self::RECENT as f64;
        // Readings that all come late by a few milliseconds are noise too.
        recent.abs() > (noise.sqrt() * 2.).max(0.001)
    }
    /// Least squares over the last ticks: position and seconds per tick.
    fn fit(&self) -> Option<(f64, f64)> {
        self.line(self.ticks.len())
    }
    /// The same over the first `n` of them, at the last of those.
    fn line(&self, n: usize) -> Option<(f64, f64)> {
        if n < 8 {
            return None;
        }
        let mean_x = (n - 1) as f64 / 2.;
        let mean_y = (0..n).map(|i| self.second(i)).sum::<f64>() / n as f64;
        let (mut xy, mut xx) = (0., 0.);
        for i in 0..n {
            let x = i as f64 - mean_x;
            xy += x * (self.second(i) - mean_y);
            xx += x * x;
        }
        let slope = xy / xx;
        Some((mean_y + slope * mean_x, slope))
    }
    fn period(&self) -> Option<f64> {
        self.fit().map(|f| f.1).filter(|p| *p > 0.)
    }
    /// The tempo, once there has been a beat of it. While a new tempo is made
    /// out it is still the one before.
    pub fn bpm(&self) -> Option<f64> {
        self.steady
    }
    /// The tempo of the last beat and a half or more, so not one in between.
    fn settled(&self) -> Option<f64> {
        let ready = self.ticks.len() >= PPQN as usize * 3 / 2;
        self.steady.filter(|_| ready)
    }
    /// The tempo another device is most likely set to. A clock measures a
    /// little fast or slow, so what is close to a whole number is one.
    fn meant(bpm: f64) -> Option<Bpm> {
        let near = (bpm - bpm.round()).abs() < 0.03;
        let bpm = if near { bpm.round() } else { bpm };
        (20.0..=666.).contains(&bpm).then(|| Bpm::neat(bpm))
    }
    /// Beats from the song's start at some moment, while it runs.
    pub fn beat(&self, at: Instant) -> Option<f64> {
        if !self.running || self.fresh {
            return None;
        }
        let (last, period) = self.fit()?;
        let since = at.saturating_duration_since(self.ticks[0]).as_secs_f64() - last;
        // Without new ticks it runs on for a beat at most.
        let ticks = (since / period).min(PPQN);
        Some((self.count as f64 + ticks) / PPQN)
    }
}

impl Studio {
    pub(super) fn sync_toggle(&mut self) -> Result<()> {
        if self.sync.enabled() {
            self.sync.disconnect();
            for s in self.control.ports.setups.values_mut() {
                s.roles.clock_out = false;
            }
            self.control_store();
            self.status = "MIDI clock and pad feedback off".into();
            return Ok(());
        }
        ensure!(
            !self.following(),
            "Turn off Clock in first, or two clocks chase each other"
        );
        let ports = &mut self.control.ports;
        if !ports.setups.values().any(|s| s.roles.clock_out) {
            // The port that the notes come from, as it always was.
            let notes = ports.with_role(|r| r.notes);
            let first = notes.into_iter().next();
            let port = first.context("Choose a duplex MIDI port on F4 first")?;
            ports.setup_mut(&port).roles.clock_out = true;
            self.control_store();
        }
        self.control_connect()?;
        ensure!(self.sync.enabled(), "Port has no writable MIDI output");
        self.status = "MIDI clock on • channel 16 CC 16–31 shows active scenes".into();
        Ok(())
    }
    /// Notice a port that went away. The clock itself needs no refresh.
    pub(super) fn sync_tick(&mut self) -> Result<()> {
        let failed = self.sync.failed.lock().ok().and_then(|mut f| f.take());
        if let Some(e) = failed {
            self.sync.disconnect();
            self.status = format!("MIDI output stopped • {e}");
        }
        self.follow_tick()
    }

    pub(super) fn following(&self) -> bool {
        self.sync.follower.is_some()
    }
    pub(super) fn follow_text(&self) -> String {
        match &self.sync.follower {
            None => "Off".into(),
            Some(f) => f.bpm().map_or("Waiting".into(), |b| format!("{b:.2} BPM")),
        }
    }
    pub(super) fn follow_toggle(&mut self) -> Result<()> {
        if self.sync.follower.take().is_some() {
            for s in self.control.ports.setups.values_mut() {
                s.roles.clock_in = false;
            }
            self.control_store();
            self.status = "Clock in off • the transport is its own again".into();
            return Ok(());
        }
        ensure!(
            !self.sync.enabled(),
            "Turn off the clock output first, or two clocks chase each other"
        );
        let ports = &self.control.ports;
        if ports.with_role(|r| r.clock_in).is_empty() {
            // From the port that the notes come from, as it always was.
            self.midi_ready()?;
            let ports = &mut self.control.ports;
            let first = ports.with_role(|r| r.notes).into_iter().next();
            let port = first.context("Choose a MIDI input on F4 first")?;
            ports.setup_mut(&port).roles.clock_in = true;
            self.control_store();
        }
        // Whatever came before is old news.
        self.midi_beats();
        self.follow_begin();
        self.status =
            "Clock in on • start, stop, tempo and position come from the MIDI input".into();
        Ok(())
    }
    pub(super) fn follow_begin(&mut self) {
        self.sync.follower = Some(Follower {
            lag: 0.05,
            ..Follower::default()
        });
    }
    fn follow_tick(&mut self) -> Result<()> {
        if self.sync.follower.is_none() {
            return Ok(());
        }
        let beats = self.midi_beats();
        self.follow_beats(beats)
    }
    pub(super) fn follow_beats(&mut self, beats: Vec<(Instant, Beat)>) -> Result<()> {
        let mut cue = None;
        for (at, beat) in beats {
            let f = self.sync.follower.as_mut().unwrap();
            // Only the last one still matters after a slow refresh.
            cue = f.feed(at, beat).or(cue);
        }
        if self.recording() || self.midi_recording() {
            // A take is as long as what it was played to.
            if let Some(p) = &self.play {
                p.steer(0.);
            }
            return Ok(());
        }
        match cue {
            Some(Cue::Stop) => {
                if self.play.is_some() {
                    self.pause()?;
                    // By now it is known better than when it started.
                    self.follow_tempo()?;
                    self.status = "Stopped by the external clock".into();
                }
            }
            Some(Cue::Play(beat)) => {
                self.follow_tempo()?;
                if let Some(f) = &mut self.sync.follower {
                    f.tries = 0;
                }
                self.follow_locate(Some(beat))?;
            }
            None => self.follow_check()?,
        }
        Ok(())
    }
    /// Take over the tempo. One that is only measured a little differently is
    /// the same, and a tempo curve stays. False if nothing changes.
    fn follow_tempo(&mut self) -> Result<bool> {
        let f = self.sync.follower.as_ref();
        let Some(bpm) = f.and_then(Follower::bpm).and_then(Follower::meant) else {
            return Ok(false);
        };
        let own = self.now.session.bpm;
        if !self.now.session.one_tempo() || (bpm.f64() - own.f64()).abs() < 0.025 {
            return Ok(false);
        }
        if self.live.running {
            // A change of tempo would end what is being played.
            self.status = format!("External clock at {bpm} BPM, project at {own}");
            return Ok(false);
        }
        if self
            .wave
            .coming_tempo(self.now.id)
            .is_some_and(|r| r.session.bpm == bpm)
        {
            // Audio is on its way to that tempo.
            return Ok(false);
        }
        self.change(|s, _, _| {
            let one = tempo::Point {
                at: 0,
                bpm,
                ramp: false,
            };
            s.retime(&[one], &s.meters()).map(drop)
        })?;
        Ok(self.now.session.bpm == bpm)
    }
    /// Start playback where the other device is by then.
    fn follow_locate(&mut self, beat: Option<f64>) -> Result<()> {
        let now = self.moment();
        let Some(f) = &self.sync.follower else {
            return Ok(());
        };
        let s = &self.now.session;
        let map = s.sections();
        let beat = f.beat(now).or(beat).unwrap_or(0.);
        let ahead = f.lag * RATE as f64;
        let mut frame = frame_of(&map, beat) + ahead;
        if self.looping {
            let whole = frame.max(0.) as u64;
            frame -= (whole - s.lap().timeline(whole)) as f64;
        }
        self.pause()?;
        ensure!(
            (frame as u64) < self.now.session.end(),
            "The external clock is past the end of this arrangement"
        );
        self.cursor = frame.round() as u64;
        self.start_playing()?;
        if let Some(f) = &mut self.sync.follower {
            (f.checked, f.off) = (Some(now), None);
        }
        self.status = "Following the external clock".into();
        Ok(())
    }
    /// Compare both clocks and stay with the other one.
    fn follow_check(&mut self) -> Result<()> {
        /// Seconds in which a distance is made up for.
        const CATCH: f64 = 2.;
        let now = self.moment();
        let (Some(f), Some(p)) = (&mut self.sync.follower, &self.play) else {
            return Ok(());
        };
        let wait = if f.tries < 3 { 250 } else { 100 };
        let due = f
            .checked
            .is_none_or(|t| now.saturating_duration_since(t).as_millis() >= wait);
        let clock = p.clock();
        let (Some(theirs), Some(ours), true) = (f.beat(now), clock.frame_at(now), due) else {
            return Ok(());
        };
        f.checked = Some(now);
        let place = frame_of(&clock.sections, theirs);
        let mut off = ours - place;
        if let Some(lap) = clock.lap {
            // Round a loop only the distance within it counts.
            let lap = lap.len() as f64;
            off = (off + lap / 2.).rem_euclid(lap) - lap / 2.;
        }
        let off = off / RATE as f64;
        if f.tries < 3 {
            f.tries += 1;
            if off.abs() < 0.012 {
                f.tries = 3;
            } else {
                // The transport came late or early by this. Start again with
                // that known, unless clips are playing already.
                f.lag = (f.lag - off).clamp(0., 1.);
                if !self.live.running {
                    return self.follow_locate(None);
                }
                return Ok(());
            }
        }
        // While a new tempo is made out it goes on as before.
        let Some(bpm) = f.settled() else {
            return Ok(());
        };
        let place = clock.timeline(place.max(0.) as u64);
        let own = tempo::at(&clock.sections, place).bpm_at(place).f64();
        let faster = bpm / own - 1.;
        if faster.abs() > audio::STEER * 0.75 {
            p.steer(0.);
            f.off = None;
            if self.follow_tempo()? {
                return self.follow_locate(None);
            }
            if !self.now.session.one_tempo() {
                self.status = format!("External clock at {bpm:.2} BPM, the song at {own:.2} here");
            }
            return Ok(());
        }
        let smooth = f.off.map_or(off, |was| was + (off - was) * 0.2);
        f.off = Some(smooth);
        p.steer(faster - smooth / CATCH);
        if smooth.abs() > 0.05 {
            // Further than it can catch up with soon.
            if !self.live.running {
                return self.follow_locate(None);
            }
            self.status = format!("{:+.0} ms from the external clock", smooth * 1000.);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    fn map(marks: &[(u64, u32)]) -> Arc<[Section]> {
        let mut s = Session {
            bpm: (marks[0].1).into(),
            ..Session::default()
        };
        for &(frame, bpm) in &marks[1..] {
            let marker = session::Marker {
                frame,
                bpm: bpm.into(),
                meter: 4,
            };
            s.timing(marker).unwrap();
        }
        s.sections().into()
    }
    /// Messages up to a frame.
    fn play(score: &mut Score, until: f64) -> Vec<Due> {
        let mut out = vec![];
        loop {
            let due = score.next();
            if due.0 >= until {
                return out;
            }
            let late = score.done(&due);
            let bytes = if due.1.is_empty() { late } else { due.1 };
            if !bytes.is_empty() {
                out.push((due.0, bytes));
            }
        }
    }

    #[test]
    fn clock_count_resync_and_pad_feedback() {
        // A beat holds 24 ticks, and the first one comes with the start.
        let mut s = Score::new(map(&[(0, 120)]), None, 0.);
        let out = play(&mut s, 24_000.);
        assert_eq!(out[0], (0., vec![0xfa, 0xf8]));
        assert_eq!(out.len(), 24);
        assert!(out[1..].iter().all(|d| d.1 == [0xf8]));
        // Started inside a song, it names the next sixteenth and begins there.
        let mut s = Score::new(map(&[(0, 120)]), None, 13_000.);
        let out = play(&mut s, 24_000.);
        assert_eq!(out[0], (18_000., vec![0xf2, 3, 0, 0xfb, 0xf8]));
        assert_eq!(out[1].0, 19_000.);
        // A light goes on with its clip, between two ticks, and out with it.
        let launch = |track, slot, frame| audio::Launch {
            track,
            slot,
            frame,
            ..Default::default()
        };
        for e in [
            launch(0, Some(2), 24_500),
            launch(1, Some(2), 24_500),
            launch(1, Some(40), 26_000),
            launch(0, Some(3), 26_500),
        ] {
            s.waiting.push(e);
        }
        let out = play(&mut s, 27_000.);
        let lights: Vec<_> = out.into_iter().filter(|d| d.1[0] == 0xbf).collect();
        assert_eq!(
            lights,
            [
                (24_500., vec![0xbf, 18, 127]),
                (26_500., vec![0xbf, 18, 0, 0xbf, 19, 127])
            ]
        );
    }

    #[test]
    fn ticks_follow_tempo_sections_and_start_over_with_a_loop() {
        // 1.5 beats at 120, then 90 BPM. Ticks never skip or bunch up.
        let m = map(&[(0, 120), (36_000, 90)]);
        let mut s = Score::new(m.clone(), None, 0.);
        let out = play(&mut s, 200_000.);
        for (k, w) in out.windows(2).enumerate() {
            let gap = w[1].0 - w[0].0;
            let want = if k < 36 { 1_000. } else { 48_000. / 36. };
            assert!((gap - want).abs() < 1e-6, "tick {k}: {gap}");
        }
        let lap = |from, to| Some(Lap { from, to });
        let mut s = Score::new(m.clone(), lap(0, 60_000), 0.);
        let out = play(&mut s, 180_001.);
        let again: Vec<_> = out.iter().filter(|d| d.1.len() > 1).collect();
        assert_eq!(again[0], &(0., vec![0xfa, 0xf8]));
        for (k, d) in again[1..].iter().enumerate() {
            let at = 60_000. * (k + 1) as f64;
            assert_eq!(**d, (at, vec![0xfc, 0xf2, 0, 0, 0xfb, 0xf8]));
        }
        assert_eq!(again.len(), 4);
        // Part of the song: every round names the sixteenth it begins with.
        let mut s = Score::new(m, lap(12_000, 36_000), 0.);
        let out = play(&mut s, 80_000.);
        let again: Vec<_> = out.iter().filter(|d| d.1.len() > 1).collect();
        assert_eq!(again[0], &(0., vec![0xfa, 0xf8]));
        for (k, d) in again[1..].iter().enumerate() {
            let at = 36_000. + 24_000. * k as f64;
            assert_eq!(**d, (at, vec![0xfc, 0xf2, 2, 0, 0xfb, 0xf8]));
        }
        assert_eq!(again.len(), 3);
        // Positions convert both ways on every section.
        let m = map(&[(0, 127), (100_000, 90), (300_001, 171)]);
        for frame in [0., 5_000.5, 100_000., 250_000., 300_001., 1e6] {
            assert!((frame_of(&m, beats(&m, frame)) - frame).abs() < 1e-6);
        }
    }

    /// Small repeatable numbers between zero and one.
    fn noise(n: u64) -> f64 {
        let x = (n as u32 ^ 0x9e37).wrapping_mul(0x85eb_ca6b);
        ((x ^ x >> 15).wrapping_mul(0xc2b2_ae35) >> 8) as f64 / (1 << 24) as f64
    }

    #[test]
    fn tick_spacing_does_not_depend_on_buffers_or_late_callbacks() {
        // Callbacks of several sizes, each up to a third of its own length
        // late, on a device whose crystal is 80 ppm fast. The thread looks
        // every two milliseconds, whatever the screen does.
        for block in [64u64, 256, 512, 1024, 2048] {
            let base = Instant::now();
            let real = 1.00008 * RATE as f64;
            let late = |k: u64| noise(k) * block as f64 / RATE as f64 / 3.;
            let mut glide = Glide::new(0., base + Duration::from_secs_f64(late(0)));
            let mut score = Score::new(map(&[(0, 127)]), None, 0.);
            let mut sent: Vec<f64> = vec![];
            for poll in 0..15_000u64 {
                let t = poll as f64 * 0.002;
                // The last callback that has happened by now.
                let mut k = (t * real / block as f64) as u64;
                while k > 0 && k as f64 * block as f64 / real + late(k) > t {
                    k -= 1;
                }
                let at = (k * block) as f64 / real + late(k);
                glide.update((k * block) as f64, base + Duration::from_secs_f64(at));
                let now = base + Duration::from_secs_f64(t);
                loop {
                    let due = score.next();
                    let when = glide.when(due.0);
                    // It sleeps for the rest of a step, to the exact moment.
                    if when > now + Duration::from_millis(2) {
                        break;
                    }
                    score.done(&due);
                    sent.push(when.saturating_duration_since(base).as_secs_f64());
                }
            }
            let ideal = 60. / 127. / PPQN / 1.00008;
            let worst = sent
                .windows(2)
                .skip(150)
                .map(|w| (w[1] - w[0] - ideal).abs())
                .fold(0., f64::max);
            assert!(sent.len() > 1_500);
            // A screen refresh alone would leave 16 ms.
            assert!(worst < 0.0006, "{block} frames: {:.3} ms", worst * 1000.);
            // Nor does the clock drift away from the audio.
            let drift = sent.last().unwrap() - (sent.len() - 1) as f64 * ideal;
            let mean = block as f64 / RATE as f64 / 6.;
            assert!((drift - mean).abs() < 0.002, "{block}: {drift}");
        }
    }

    type Message = (Instant, Vec<u8>);
    /// Keeps what is written, with the time.
    #[derive(Clone, Default)]
    struct Receiver(Arc<Mutex<Vec<Message>>>);
    impl Write for Receiver {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let now = Instant::now();
            self.0.lock().unwrap().push((now, buf.to_vec()));
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_running_clock_holds_its_jitter_bound_on_a_virtual_receiver() -> Result<()> {
        let s = Studio::new(None)?.now.session;
        let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let receiver = Receiver::default();
        let mut sync = Sync::default();
        sync.open(receiver.clone())?;
        sync.play(p.clock());
        // A device with large buffers in real time, on a thread of its own.
        let quit = Arc::new(AtomicBool::new(false));
        let halt = quit.clone();
        let device = std::thread::spawn(move || {
            let begin = Instant::now();
            for k in 0.. {
                let at = begin + Duration::from_secs_f64(k as f64 * 1024. / RATE as f64);
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                if halt.load(Relaxed) {
                    return out;
                }
                out.play(1024, Instant::now());
            }
            unreachable!()
        });
        std::thread::sleep(Duration::from_millis(4_000));
        sync.stop();
        sync.disconnect();
        quit.store(true, Relaxed);
        drop(device.join().unwrap());
        p.stop()?;
        let got = receiver.0.lock().unwrap().clone();
        assert_eq!(got[0].1, [0xfa, 0xf8]);
        assert_eq!(got.last().unwrap().1, [0xfc]);
        let ticks: Vec<_> = got.iter().filter(|m| m.1.ends_with(&[0xf8])).collect();
        // 48 ticks a second at 120 BPM.
        assert!((170..=196).contains(&ticks.len()), "{} ticks", ticks.len());
        let ideal = 1. / 48.;
        let mut off: Vec<f64> = ticks
            .windows(2)
            .skip(48)
            .map(|w| ((w[1].0 - w[0].0).as_secs_f64() - ideal).abs())
            .collect();
        off.sort_by(f64::total_cmp);
        // The scheduler of a busy machine owns the worst case. Nearly all
        // ticks must still be far closer than any screen refresh.
        let (half, most) = (off[off.len() / 2], off[off.len() * 9 / 10]);
        assert!(half < 0.001, "median {:.3} ms", half * 1000.);
        assert!(most < 0.004, "90 percent {:.3} ms", most * 1000.);
        Ok(())
    }

    /// Ticks of another device from beat zero on, read up to 2 ms late.
    fn external(base: Instant, bpm: f64, from: u64, to: u64) -> Vec<(Instant, Beat)> {
        (from..to)
            .map(|k| {
                let t = k as f64 * 60. / bpm / PPQN + noise(k) * 0.002;
                (base + Duration::from_secs_f64(t), Beat::Tick)
            })
            .collect()
    }

    #[test]
    fn an_external_clock_gives_tempo_position_start_and_stop() {
        let base = Instant::now() + Duration::from_secs(5);
        let mut f = Follower::default();
        // Free-running ticks give a tempo before anything starts.
        for (at, b) in external(base, 128., 0, 60) {
            assert_eq!(f.feed(at, b), None);
        }
        assert!((f.bpm().unwrap() - 128.).abs() < 0.15, "{:?}", f.bpm());
        let at = |k: f64| base + Duration::from_secs_f64(k * 60. / 128. / PPQN);
        assert!(f.beat(at(60.)).is_none());
        // The first tick after a start is the first beat.
        assert_eq!(f.feed(at(59.5), Beat::Start), None);
        let mut cues = vec![];
        for (t, b) in external(base, 128., 60, 160) {
            cues.extend(f.feed(t, b));
        }
        assert_eq!(cues, [Cue::Play(0.)]);
        // Between ticks it runs on. 105 ticks in are 4.375 beats.
        let beat = f.beat(at(165.)).unwrap();
        assert!((beat - 105. / PPQN).abs() < 0.004, "{beat}");
        // Lost ticks do not run on for ever.
        assert!(f.beat(at(5_000.)).unwrap() < beat + 1.01);
        assert_eq!(f.feed(at(160.), Beat::Stop), Some(Cue::Stop));
        assert_eq!(f.feed(at(160.1), Beat::Stop), None);
        assert!(f.beat(at(161.)).is_none());
        // Continue goes on where it stopped, or from a new position.
        f.feed(at(170.), Beat::Continue);
        assert_eq!(f.feed(at(171.), Beat::Tick), Some(Cue::Play(100. / PPQN)));
        f.feed(at(172.), Beat::Stop);
        f.feed(at(172.), Beat::Position(33));
        f.feed(at(172.), Beat::Continue);
        assert_eq!(f.feed(at(173.), Beat::Tick), Some(Cue::Play(8.25)));
        // A new tempo replaces the old one instead of mixing with it.
        let base = at(200.);
        for (t, b) in external(base, 90., 0, 60) {
            f.feed(t, b);
        }
        assert!((f.bpm().unwrap() - 90.).abs() < 0.15, "{:?}", f.bpm());
    }
}
