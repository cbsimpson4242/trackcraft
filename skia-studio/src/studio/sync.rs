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
    io::Write,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

#[path = "sync/code.rs"]
mod code;
#[path = "sync/filter.rs"]
mod filter;
#[path = "sync/follow.rs"]
mod follow;
#[path = "sync/meet.rs"]
mod meet;
#[path = "sync/member.rs"]
mod member;
#[path = "sync/net.rs"]
pub(super) mod net;
#[path = "sync/page.rs"]
pub(super) mod page;
#[path = "sync/prefs.rs"]
mod prefs;
#[path = "sync/rail.rs"]
mod rail;
#[path = "sync/send.rs"]
mod send;
#[path = "sync/wire.rs"]
mod wire;
pub(super) use follow::Follower;
pub(super) use net::PORTS;
pub(super) use code::Tape;
pub(super) use send::Way;
use send::{send, stays, Order, Sender};

/// Ticks in a quarter note, and in the sixteenths song positions count.
const PPQN: f64 = 24.;
const PER_STEP: u64 = 6;
/// Scenes with a light on the controller.
const LIGHTS: usize = 16;

/// Beats from the start of the song to a timeline frame, and back.
use crate::session::tempo::{beat as beats, place as frame_of};

/// The audio clock seen through its callbacks. They come in blocks and a
/// little late now and then, so a second-order loop follows their average.
/// Notes for instruments outside go by it, at the time of the callbacks. The
/// clock and all that stays with others needs to know when a frame is heard,
/// on a busy machine as well, for which there is `rail`.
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
        let by = Duration::from_secs_f64(t.abs());
        match t < 0. {
            true => self.base.checked_sub(by).unwrap_or(self.base),
            false => self.base + by,
        }
    }
    /// The frame that is due at some moment.
    pub fn frame_at(&self, at: Instant) -> f64 {
        // A playback that is held back tells before when it begins.
        let t = at.saturating_duration_since(self.base).as_secs_f64()
            - self.base.saturating_duration_since(at).as_secs_f64();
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
    /// It has been told of another place before.
    again: bool,
    /// It has not heard so far, and is told with the next sixteenth.
    tell: bool,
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
            again: false,
            tell: false,
            playing: vec![],
            lit: 0,
            waiting: Waiting::default(),
        }
    }
    /// Song positions name sixteenths. Mid-song the first one that is still to
    /// come starts the receiver, together with its own tick.
    fn first(map: &[Section], frame: f64) -> u64 {
        // A line that lies between two frames is not missed for that.
        let at = beats(map, (frame - 0.51).max(0.)) * PPQN;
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
        let again = self.lap_start > 0. || self.again;
        if !self.located || self.tell && self.tick.is_multiple_of(PER_STEP) {
            if self.tick == 0 {
                if again {
                    out.extend([0xfc, 0xf2, 0, 0, 0xfb]);
                } else {
                    out.push(0xfa);
                }
            } else {
                let step = (self.tick / PER_STEP).min(16383);
                if again && !self.located {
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
            self.tell &= due.1.len() == 1;
            (self.located, self.again) = (true, false);
            self.tick += 1;
            return vec![];
        }
        for e in self.waiting.take(due.0 as u64 + 1) {
            // The lights are those of the clips with music.
            if session::launcher::Rail::numbered(e.track).is_some() {
                continue;
            }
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

/// The sending side.
#[derive(Default)]
pub(super) struct Sync {
    orders: Option<mpsc::Sender<Order>>,
    worker: Option<JoinHandle<()>>,
    failed: Arc<Mutex<Option<String>>>,
    pub(super) follower: Option<Follower>,
    pub(super) meet: meet::Meet,
    pub(super) prefs: prefs::Prefs,
    path: Option<PathBuf>,
    /// The playhead and the tempo there that receivers know while nothing
    /// plays.
    rest: Option<(u64, Bpm)>,
    /// The page of all this is on show instead of the Session page.
    pub open: bool,
    /// The part of it about MIDI, the port that is chosen there, and whether
    /// that is about following it.
    pub midi: bool,
    port: usize,
    from: bool,
    /// The page of the devices there that send a clock.
    leaf: usize,
}
impl Sync {
    pub fn enabled(&self) -> bool {
        self.orders.is_some()
    }
    /// Send to these ports, each in its own way.
    pub fn open_all(
        &mut self,
        ports: Vec<(Box<dyn Write + Send>, Way)>,
        tape: code::Tape,
    ) -> Result<()> {
        self.disconnect();
        self.rest = None;
        self.launch(Sender::new(ports, tape))
    }
    fn launch(&mut self, sender: Sender) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let failed = self.failed.clone();
        let run = move || {
            if let Err(e) = send(sender, &rx) {
                *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.to_string());
            }
        };
        let thread = std::thread::Builder::new().name("midi-clock".into());
        let worker = thread.spawn(run)?;
        // It sleeps nearly all the time. Where the system allows, it does not
        // wait for anything ordinary when it wakes up.
        audio::pool::prefer(&worker, true);
        self.worker = Some(worker);
        self.orders = Some(tx);
        Ok(())
    }
    fn order(&self, order: Order) {
        if let Some(tx) = &self.orders {
            let _ = tx.send(order);
        }
    }
    /// The transport runs. Harmless while nothing is sent.
    pub fn play(&self, clock: Clock) {
        self.order(Order::Play(clock));
    }
    /// Playback goes on with this clock, once that begins.
    pub fn go_on(&self, clock: Clock) {
        self.order(Order::GoOn(clock));
    }
    /// The same ports in another way.
    pub fn ways(&self, ways: Vec<Way>, tape: code::Tape) {
        self.order(Order::Ways(ways, tape));
    }
    pub fn stop(&mut self) {
        self.order(Order::Stop);
    }
    /// Wait until all that was ordered so far has been done, so that others can
    /// go on at the same ports.
    pub fn settle(&self) {
        if self.enabled() {
            let (tx, rx) = mpsc::channel();
            self.order(Order::Settle(tx));
            let _ = rx.recv_timeout(Duration::from_millis(500));
        }
    }
    /// Wait until the thread has gone round after this moment, so that it has
    /// sent all that was due by now.
    #[cfg(test)]
    pub fn caught_up(&self) {
        for _ in 0..2 {
            if self.enabled() {
                let (tx, rx) = mpsc::channel();
                self.order(Order::Settle(tx));
                rx.recv_timeout(Duration::from_secs(20)).expect("it hangs");
            }
        }
    }
    /// Wait until the thread has sent all that belongs to the last block, which
    /// has so many frames. It goes by the clock on the wall.
    #[cfg(test)]
    pub fn played(&self, block: usize) {
        if self.enabled() {
            let (tx, rx) = mpsc::channel();
            self.order(Order::Reach(block as f64, tx));
            // The thread ends when all its ports are gone.
            let end = rx.recv_timeout(Duration::from_secs(20));
            assert_ne!(end, Err(mpsc::RecvTimeoutError::Timeout), "it hangs");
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

impl Studio {
    pub(super) fn sync_toggle(&mut self) -> Result<()> {
        if self.sync.enabled() {
            self.sync.disconnect();
            for s in self.control.ports.setups.values_mut() {
                s.roles.clock_out = false;
            }
            self.control_store();
            self.status = say("MIDI clock and pad feedback off").into();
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
        self.status = say("MIDI clock on • channel 16 CC 16–31 shows active scenes").into();
        Ok(())
    }
    /// Notice a port that went away. The clock itself needs no refresh.
    pub(super) fn sync_tick(&mut self) -> Result<()> {
        let failed = self.sync.failed.lock().ok().and_then(|mut f| f.take());
        if let Some(e) = failed {
            self.sync.disconnect();
            self.status = said!("MIDI output stopped • {e}", e);
        }
        self.follow_tick()?;
        self.meet_tick()?;
        self.sync_rest();
        Ok(())
    }
    /// How each port that gets the clock is sent it, in the order of those.
    pub(super) fn sync_ways(&self) -> Vec<Way> {
        let ports = &self.sync.prefs.ports;
        let of = |p: &String| ports.get(p.rsplit_once('#').map_or(p.as_str(), |(id, _)| id));
        let ports = self.control.clocked.iter();
        ports
            .map(|p| of(p).map(|w| w.to).unwrap_or_default())
            .collect()
    }
    /// Seconds by which something has to be sent before it is heard.
    fn sync_early(&self) -> f64 {
        if !self.sync.enabled() {
            return 0.;
        }
        let least = self.sync_ways().iter().map(|w| w.offset).fold(0., f32::min);
        match least < 0. {
            true => f64::from(-least) / 1e3 + 0.01,
            false => 0.,
        }
    }
    /// Tell receivers where the playhead is while nothing plays.
    fn sync_rest(&mut self) {
        if !self.sync.enabled() {
            return;
        }
        if self.play.is_some() {
            self.sync.rest = None;
            return;
        }
        let s = self.time_base();
        let bpm = s.section(self.cursor).bpm_at(self.cursor);
        let new = (self.cursor, bpm);
        let old = self.sync.rest.replace(new);
        if old.is_none_or(|o| o.1 != bpm) {
            self.sync.order(Order::Tempo(bpm.f64()));
        }
        // Where it has stopped they know themselves.
        if old.is_some_and(|o| o.0 != self.cursor) {
            let place = self.cursor as f64;
            let beat = beats(&self.now.session.sections(), place);
            self.sync.order(Order::Locate(beat, place));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{follow::Cue, *};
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

    /// The thread itself, in real time. When a message *arrives* depends on
    /// when a busy machine lets this program run at all, so that is not what
    /// is measured: the clock notes for what moment it meant each message, and
    /// those moments have to be as even as an instrument needs them. That a
    /// late wake-up moves nothing after it is tested on made-up time, in
    /// `send_tests.rs`.
    #[test]
    fn the_running_clock_holds_its_jitter_bound_on_a_virtual_receiver() -> Result<()> {
        let s = Studio::new(None)?.now.session;
        let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let receiver = Receiver::default();
        let port: Box<dyn Write + Send> = Box::new(receiver.clone());
        let mut sender = Sender::new(vec![(port, Way::default())], code::Tape::default());
        let log = Arc::new(Mutex::new(vec![]));
        sender.log = Some(log.clone());
        let mut sync = Sync::default();
        sync.launch(sender)?;
        sync.play(p.clock());
        // A device with large buffers in real time, on a thread of its own. It
        // asks for each at the time that a device would.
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
                out.play(1024, at);
            }
            unreachable!()
        });
        std::thread::sleep(Duration::from_millis(4_000));
        sync.stop();
        sync.disconnect();
        quit.store(true, Relaxed);
        drop(device.join().unwrap());
        p.stop()?;
        // Everything arrives, in order.
        let got = receiver.0.lock().unwrap().clone();
        let log = log.lock().unwrap();
        assert!(got.iter().map(|m| &m.1).eq(log.iter().map(|m| &m.bytes)));
        assert_eq!(got[0].1, [0xfa, 0xf8]);
        assert_eq!(got.last().unwrap().1, [0xfc]);
        let ticks: Vec<_> = log.iter().filter(|m| m.bytes.ends_with(&[0xf8])).collect();
        // 48 ticks a second at 120 BPM.
        assert!((170..=196).contains(&ticks.len()), "{} ticks", ticks.len());
        let ideal = 1. / 48.;
        let mut off: Vec<f64> = ticks
            .windows(2)
            .skip(48)
            .map(|w| ((w[1].due - w[0].due).as_secs_f64() - ideal).abs())
            .collect();
        off.sort_by(f64::total_cmp);
        let (half, most) = (off[off.len() / 2], off[off.len() * 9 / 10]);
        assert!(half < 0.001, "median {:.3} ms", half * 1000.);
        assert!(most < 0.004, "90 percent {:.3} ms", most * 1000.);
        // Nothing is ever sent too soon. How late, the machine decides.
        assert!(ticks.iter().all(|m| m.went >= m.due));
        let mut late: Vec<_> = ticks.iter().map(|m| m.went - m.due).collect();
        late.sort();
        println!(
            "ticks {:.3} ms apart from even, sent {:?} late in the middle and {:?} at worst",
            off[off.len() - 1] * 1e3,
            late[late.len() / 2],
            late[late.len() - 1]
        );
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
