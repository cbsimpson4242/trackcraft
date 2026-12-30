// SPDX-License-Identifier: GPL-3.0-or-later
//! A tone that nobody hears, to find out whether the device runs without gaps.
//!
//! It is made while it plays, by a thread that has the priority of the one that
//! hands out a mix, and goes through a queue as short as one can be without
//! gaps of its own. At the end of the way it is multiplied by nothing.
use super::*;
use crate::audio::exact::Exact;
use std::{sync::atomic::AtomicU32, time::Instant};

/// How long a test takes.
pub const SECONDS: u32 = 5;
/// How often the thread looks for room in the queue.
const LOOK: Duration = Duration::from_millis(1);

/// How a test went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quiet {
    /// Times that something ran dry.
    pub gaps: u64,
    /// Milliseconds that a thread was woken too late, at most.
    pub late: f32,
}
/// A test under way.
pub struct Silent {
    rig: Rig,
    stats: Arc<Stats>,
    _plug: rig::Plug,
    worker: Option<JoinHandle<()>>,
    halt: Arc<AtomicBool>,
    late: Arc<AtomicU32>,
    frames: u64,
    gaps: u64,
    began: Instant,
}
impl Silent {
    pub fn start(rig: &Rig) -> Result<Self> {
        let shape = rig.output()?;
        let frames = u64::from(SECONDS * shape.rate);
        let block = (rig.report().output).map_or(0, |s| s.block as usize);
        // Two blocks of the device, and what goes by until the next look.
        let room = (2 * block).max(shape.rate as usize / 50);
        let (mut tx, rx) = RingBuffer::<Frame>::new(room);
        let halt = Arc::new(AtomicBool::new(false));
        let late = Arc::new(AtomicU32::new(0));
        let (stop, told) = (halt.clone(), late.clone());
        let step = std::f64::consts::TAU * 440. / f64::from(shape.rate);
        // The queue is full before the device asks for the first frame.
        let mut left = (0..frames).map(move |n| {
            let x = (n as f64 * step).xsin() as f32 * 0.;
            [x; 2]
        });
        let mut fill = move || {
            while tx.slots() > 0 {
                let Some(frame) = left.next() else {
                    return false;
                };
                let _ = tx.push(frame);
            }
            true
        };
        fill();
        let thread = thread::Builder::new().name("silent-test".into());
        let worker = thread.spawn(move || {
            while !stop.load(Relaxed) && fill() {
                let slept = Instant::now();
                thread::sleep(LOOK);
                let over = slept.elapsed().saturating_sub(LOOK).as_secs_f32() * 1000.;
                if over > f32::from_bits(told.load(Relaxed)) {
                    told.store(over.to_bits(), Relaxed);
                }
            }
        })?;
        pool::prefer(&worker, pool::threads() > 1);
        let stats: Arc<Stats> = Default::default();
        let speaker = Speaker::new(rx, stats.clone(), 1);
        let gaps = rig.report().dropouts;
        let plug = rig.play(speaker, vec![Feed::Send(Jack::Pair(0))], true, vec![])?;
        Ok(Self {
            rig: rig.clone(),
            stats,
            _plug: plug,
            worker: Some(worker),
            halt,
            late,
            frames,
            gaps,
            began: Instant::now(),
        })
    }
    /// How much of it is over, from zero to one.
    pub fn done(&self) -> f32 {
        (self.stats.frames.load(Relaxed) as f32 / self.frames as f32).min(1.)
    }
    /// Go on. Some once there is a result.
    pub fn poll(&mut self) -> Option<Result<Quiet>> {
        if self.stats.failed.load(Relaxed) {
            return Some(Err(anyhow::anyhow!("The audio device went away")));
        }
        if self.done() >= 1. || self.stats.finished.load(Relaxed) {
            let gaps = self.rig.report().dropouts.saturating_sub(self.gaps);
            let late = f32::from_bits(self.late.load(Relaxed));
            return Some(Ok(Quiet { gaps, late }));
        }
        // A device that takes much longer does not run.
        let slow = self.began.elapsed() > Duration::from_secs(u64::from(SECONDS) * 3);
        slow.then(|| Err(anyhow::anyhow!("The audio device does not run")))
    }
}
impl Drop for Silent {
    fn drop(&mut self) {
        self.halt.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
