// SPDX-License-Identifier: GPL-3.0-or-later
//! How long sound takes from an output of the device to one of its inputs.
//!
//! A short burst of noise goes out, and what comes in is compared with it at
//! every distance. Noise is like itself only where it fits exactly, so the best
//! fit is right to the sample, whatever the level, the polarity or a filter on
//! the way. Where nothing stands out there is no answer.
use super::{
    rig::{Plug, Rig},
    *,
};
use std::time::Instant;

/// Length of the burst, in device frames, and its level.
const BURST: usize = 4096;
const LEVEL: f32 = 0.25;
/// Longest round trip that is looked for, in seconds.
const REACH: usize = 1;
/// How alike the best place has to be, and how much more than any other.
const ALIKE: f64 = 0.35;
const CLEAR: f64 = 1.6;
/// Places this close to the best one belong to it.
const NEAR: usize = 48;
/// About -70 dBFS on average. Below that there is only the noise of an input.
const FLOOR: f64 = 3e-4;

/// The burst, the same every time.
fn burst() -> Vec<f32> {
    let mut x = 0x9e37_79b9u32;
    let step = |_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x as i32 as f64 / i32::MAX as f64) as f32 * LEVEL
    };
    (0..BURST).map(step).collect()
}
/// Where `sent` is found in `heard`, among `reach` places from the start.
fn find(sent: &[f32], heard: &[f32], reach: usize) -> Result<usize> {
    let reach = reach.min((heard.len() + 1).saturating_sub(sent.len()));
    ensure!(reach > 0, "Nothing was recorded");
    let own: f64 = sent.iter().map(|x| *x as f64 * *x as f64).sum();
    let square = |x: f32| x as f64 * x as f64;
    let mut power: f64 = heard[..sent.len()].iter().map(|x| square(*x)).sum();
    let mut alike = Vec::with_capacity(reach);
    let (mut best, mut loud) = ((0., 0), 0f64);
    for at in 0..reach {
        let part = &heard[at..at + sent.len()];
        let mut sums = [0f32; 16];
        for (x, y) in part
            .as_chunks::<16>()
            .0
            .iter()
            .zip(sent.as_chunks::<16>().0)
        {
            for ((s, x), y) in sums.iter_mut().zip(x).zip(y) {
                *s += x * y;
            }
        }
        let sum: f64 = sums.iter().map(|s| *s as f64).sum();
        loud = loud.max(power);
        // Quiet stretches would look like anything.
        let quiet = FLOOR * FLOOR * sent.len() as f64;
        let r = sum.abs() / (own * power.max(quiet)).sqrt();
        if r > best.0 {
            best = (r, at);
        }
        alike.push(r);
        if at + 1 < reach {
            power += square(heard[at + sent.len()]) - square(heard[at]);
        }
    }
    let level = (loud / sent.len() as f64).sqrt();
    ensure!(
        level > FLOOR,
        "The input stays silent. Check the cable and the ports"
    );
    let far = |(at, _): &(usize, &f64)| at.abs_diff(best.1) > NEAR;
    let other = alike.iter().enumerate().filter(far).map(|x| *x.1);
    let other = other.fold(0., f64::max);
    ensure!(
        best.0 >= ALIKE && best.0 > other * CLEAR,
        "The test signal is not in what the input hears. Check the cable, the ports and the levels"
    );
    Ok(best.1)
}

/// What was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// Frames of the device from the program and back.
    pub frames: u64,
    pub rate: u32,
    /// What the device tells about both ways.
    pub told: u64,
}
impl Found {
    fn timeline(&self, frames: i64) -> i64 {
        (frames as f64 * Rate::FILE.f64() / self.rate as f64).round() as i64
    }
    /// Frames of the timeline, as hardware devices want it.
    pub fn round_trip(&self) -> i64 {
        self.timeline(self.frames as i64)
    }
    /// What the device does not know of, as recording wants it.
    pub fn offset(&self) -> i64 {
        self.timeline(self.frames as i64 - self.told as i64)
    }
}

enum Stage {
    /// Until both ways are in step.
    Wait(Instant),
    Listen {
        player: Arc<Stats>,
        _plug: Plug,
    },
    Think(mpsc::Receiver<Result<u64>>),
}
/// A measurement under way.
pub struct Probe {
    rig: Rig,
    out: Jack,
    line: takes::Line,
    drain: takes::Drain,
    heard: Vec<f32>,
    began: Instant,
    stage: Option<Stage>,
}
impl Probe {
    pub fn start(rig: &Rig, out: Jack, input: Jack) -> Result<Self> {
        let shape = rig.output()?;
        ensure!(
            out.there(shape.channels),
            "Output {} is not there. This device has {}",
            out.label(),
            shape.channels
        );
        let mut line = takes::Line::through(rig, input.last() + 1, Rate::FILE)?;
        ensure!(
            line.rate == shape.rate,
            "Input and output run at different rates"
        );
        let drain = line.overhear(vec![input.first()], shape.rate as usize * (REACH + 2))?;
        Ok(Self {
            rig: rig.clone(),
            out,
            line,
            drain,
            heard: vec![],
            began: Instant::now(),
            stage: Some(Stage::Wait(Instant::now())),
        })
    }
    /// Go on. Some once there is a result.
    pub fn poll(&mut self) -> Option<Result<Found>> {
        self.step().transpose()
    }
    fn step(&mut self) -> Result<Option<Found>> {
        let mut block = vec![];
        while self.drain.take(4096, &mut block) {
            self.heard.extend_from_slice(&block);
        }
        ensure!(!self.line.failed(), "The input was lost");
        let slow = self.began.elapsed() > Duration::from_secs(20);
        ensure!(!slow, "The audio device does not run");
        let gap = self.rig.health().gap();
        let rate = self.line.rate as usize;
        let mut found = None;
        let stage = match self.stage.take().context("The measurement is over")? {
            Stage::Wait(_) if gap.is_some() && !self.heard.is_empty() => {
                let sent = burst();
                let (mut tx, rx) = RingBuffer::new(BURST);
                for x in sent {
                    let _ = tx.push([x; 2]);
                }
                drop(tx);
                let player: Arc<Stats> = Default::default();
                let speaker = Speaker::new(rx, player.clone(), 1);
                let plug = self
                    .rig
                    .play(speaker, vec![Feed::Send(self.out)], false, vec![])?;
                Stage::Listen {
                    player,
                    _plug: plug,
                }
            }
            Stage::Listen { player, _plug } => {
                ensure!(!player.failed.load(Relaxed), "The output was lost");
                let place = || {
                    let ear = self.line.zero()? + self.drain.began()? as i64;
                    // Where the first frame that went out would be in what came
                    // in, if it took no time at all.
                    Some(player.born()? - gap? - ear)
                };
                match place() {
                    Some(from)
                        if self.heard.len() as i64 >= from + (REACH * rate + BURST) as i64 =>
                    {
                        // It cannot be there before it went out.
                        let skip = (-from).max(0) as u64;
                        let heard = self.heard.split_off(from.max(0) as usize);
                        let (tx, rx) = mpsc::channel();
                        thread::spawn(move || {
                            let found = find(&burst(), &heard, REACH * rate);
                            let _ = tx.send(found.map(|at| at as u64 + skip));
                        });
                        Stage::Think(rx)
                    }
                    _ => Stage::Listen { player, _plug },
                }
            }
            Stage::Think(rx) => match rx.try_recv() {
                Ok(at) => {
                    let report = self.rig.report();
                    found = Some(Found {
                        frames: at?,
                        rate: rate as u32,
                        told: report.late_out as u64 + report.late_in as u64,
                    });
                    return Ok(found);
                }
                Err(mpsc::TryRecvError::Empty) => Stage::Think(rx),
                Err(_) => bail!("The measurement failed"),
            },
            stage => stage,
        };
        self.stage = Some(stage);
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_burst_is_found_exactly_or_not_at_all() {
        let sent = burst();
        let mut noise = 1u32;
        let mut hiss = |level: f32| {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            noise as i32 as f32 / i32::MAX as f32 * level
        };
        for (at, gain) in [(0, 1.), (1, 0.01), (777, -0.3), (2999, 1.)] {
            let mut heard: Vec<f32> = (0..BURST + 3000).map(|_| hiss(0.0005)).collect();
            for (y, x) in heard[at..].iter_mut().zip(&sent) {
                *y += x * gain;
            }
            assert_eq!(find(&sent, &heard, 3000).unwrap(), at);
        }
        let silent = vec![0f32; BURST + 3000];
        assert!(find(&sent, &silent, 3000).is_err());
        let quiet: Vec<f32> = (0..BURST + 3000).map(|_| hiss(0.0001)).collect();
        assert!(find(&sent, &quiet, 3000).is_err());
        let loud: Vec<f32> = (0..BURST + 3000).map(|_| hiss(0.5)).collect();
        assert!(find(&sent, &loud, 3000).is_err());
        let tone = |i: usize| (i as f32 * 0.05).sin() * 0.5;
        let tone: Vec<f32> = (0..BURST + 3000).map(tone).collect();
        assert!(find(&sent, &tone, 3000).is_err());
    }
}
