// SPDX-License-Identifier: GPL-3.0-or-later
//! A soft tone that comes and goes, left and then right, so that somebody can
//! find out whether the program is heard at all.
//!
//! It belongs to the program, as the sound of the metronome does. It is made
//! while it plays, like the silent test, and goes straight to a connector: it is
//! no part of a mix, so no project, file or take has it, and the levels of the
//! monitors do not change how loud it is. It begins soft, goes from one level to
//! the next without a step, and has a level that it never gets beyond.
use super::*;
use crate::audio::exact::Exact;
use std::{sync::atomic::AtomicI32, time::Instant};
use trackcraft_native::glide::Glide;

/// How loud it can be, in decibels below full scale, and how loud it begins.
pub const LEVELS: [i32; 5] = [-42, -36, -30, -24, -18];
pub const FIRST: i32 = -36;
/// How high it is, in hertz.
pub const PITCH: u32 = 440;
/// Seconds that it takes to come and go on one side, and the silence after.
pub const SWELL: f64 = 1.;
pub const PAUSE: f64 = 0.25;
/// Seconds that another level or the end takes.
const FADE: f64 = 0.05;
/// How often the thread looks for room in the queue.
const LOOK: Duration = Duration::from_millis(1);
/// A device that takes nothing for so long does not run.
const STUCK: Duration = Duration::from_secs(3);

/// No level at all: it ends.
const OVER: i32 = i32::MIN;

/// Where the tone is at a frame.
#[derive(Clone, Copy)]
struct Shape {
    rate: f64,
    swell: u64,
    half: u64,
    /// Both sides at once, for a connector with one channel.
    mono: bool,
}
impl Shape {
    fn new(rate: u32, mono: bool) -> Self {
        let rate = f64::from(rate);
        let swell = (SWELL * rate) as u64;
        Self {
            rate,
            swell,
            half: swell + (PAUSE * rate) as u64,
            mono,
        }
    }
    /// How far it has come, from 0 to 1, and on which side. Nothing in between.
    fn swell(&self, n: u64) -> Option<(f64, bool)> {
        let at = n % self.half;
        let right = n / self.half % 2 == 1;
        let turn = std::f64::consts::TAU * at as f64 / self.swell as f64;
        (at < self.swell).then(|| (0.5 - 0.5 * turn.xcos(), right))
    }
    fn sides(&self, x: f64, right: bool) -> Frame {
        let x = x as f32;
        match (self.mono, right) {
            (true, _) => [x; 2],
            (_, false) => [x, 0.],
            (_, true) => [0., x],
        }
    }
    fn frame(&self, n: u64) -> Frame {
        let Some((loud, right)) = self.swell(n) else {
            return [0.; 2];
        };
        // Each time begins at the start of a wave.
        let wave = std::f64::consts::TAU * f64::from(PITCH) * (n % self.half) as f64 / self.rate;
        self.sides(loud * wave.xsin(), right)
    }
}
fn gain(level: i32) -> f64 {
    match level {
        OVER => 0.,
        db => 10f64.xpowf(f64::from(db.clamp(LEVELS[0], LEVELS[4])) / 20.),
    }
}

/// The tone while it is heard.
pub struct Tone {
    stats: Arc<Stats>,
    _plug: rig::Plug,
    worker: Option<JoinHandle<()>>,
    halt: Arc<AtomicBool>,
    level: Arc<AtomicI32>,
    shape: Shape,
    /// What the device had taken at the last look, and when that was less.
    moved: (u64, Instant),
}
impl Tone {
    /// Play it on a connector of the device until it is stopped.
    pub fn start(rig: &Rig, jack: Jack, level: i32) -> Result<Self> {
        let out = rig.output()?;
        ensure!(
            jack.there(out.channels),
            "Output {} is not there. This device has {}",
            jack.label(),
            out.channels
        );
        let shape = Shape::new(out.rate, jack.width() == 1);
        let block = (rig.report().output).map_or(0, |s| s.block as usize);
        // Two blocks of the device, and what goes by until the next look.
        let room = (2 * block).max(out.rate as usize / 50);
        let (mut tx, rx) = RingBuffer::<Frame>::new(room);
        let halt = Arc::new(AtomicBool::new(false));
        let level = Arc::new(AtomicI32::new(level));
        let (stop, goal) = (halt.clone(), level.clone());
        let mut glide = Glide::<1>::new((FADE * shape.rate) as usize);
        glide.aim([gain(goal.load(Relaxed))]);
        let mut n = 0;
        let mut fill = move || {
            let to = goal.load(Relaxed);
            glide.aim([gain(to)]);
            while tx.slots() > 0 {
                if to == OVER && !glide.open() {
                    return false;
                }
                let [loud] = glide.next();
                let frame = shape.frame(n).map(|x| (f64::from(x) * loud) as f32);
                let _ = tx.push(frame);
                n += 1;
            }
            true
        };
        // The queue is full before the device asks for the first frame.
        fill();
        let thread = thread::Builder::new().name("test-tone".into());
        let worker = thread.spawn(move || {
            while !stop.load(Relaxed) && fill() {
                thread::sleep(LOOK);
            }
        })?;
        pool::prefer(&worker, pool::threads() > 1);
        let stats: Arc<Stats> = Default::default();
        let speaker = Speaker::new(rx, stats.clone(), 1);
        let plug = rig.play(speaker, vec![Feed::Send(jack)], true, vec![])?;
        Ok(Self {
            stats,
            _plug: plug,
            worker: Some(worker),
            halt,
            level,
            shape,
            moved: (0, Instant::now()),
        })
    }
    /// Go to another level. It is never louder than the last of `LEVELS`.
    pub fn set(&self, level: i32) {
        if !self.stopping() {
            self.level.store(level, Relaxed);
        }
    }
    /// Let it fade out. `poll` tells when that is over.
    pub fn stop(&self) {
        self.level.store(OVER, Relaxed);
    }
    pub fn stopping(&self) -> bool {
        self.level.load(Relaxed) == OVER
    }
    /// The highest sample of each side at the frame that is heard now, as the
    /// device tells. Nothing while the device takes nothing.
    pub fn levels(&self) -> [f32; 2] {
        let gone = self.stats.frames.load(Relaxed);
        let late = u64::from(self.stats.late.load(Relaxed));
        let heard = gone.checked_sub(late.max(1));
        match heard.and_then(|n| self.shape.swell(n)) {
            Some((loud, right)) => {
                let x = loud * gain(self.level.load(Relaxed));
                self.shape.sides(x, right)
            }
            None => [0.; 2],
        }
    }
    /// Look after it. Some once it is over, by itself or by `stop`.
    pub fn poll(&mut self) -> Option<Result<()>> {
        if self.stats.failed.load(Relaxed) {
            return Some(Err(anyhow::anyhow!("The audio device went away")));
        }
        if self.stats.finished.load(Relaxed) {
            return Some(Ok(()));
        }
        let gone = self.stats.frames.load(Relaxed);
        if gone != self.moved.0 {
            self.moved = (gone, Instant::now());
        }
        let stuck = self.moved.1.elapsed() > STUCK;
        stuck.then(|| match self.stopping() {
            true => Ok(()),
            false => Err(anyhow::anyhow!("The audio device does not run")),
        })
    }
}
impl Drop for Tone {
    fn drop(&mut self) {
        self.halt.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
#[path = "tone_tests.rs"]
mod tests;
