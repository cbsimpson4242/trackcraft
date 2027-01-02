// SPDX-License-Identifier: GPL-3.0-or-later
//! How an oscillator outside answers to voltages.
//!
//! A row of steady voltages goes out, with the gate up, and the pitch of what
//! comes back says what each of them is worth. From that comes a table of the
//! volts to send for every pitch (`sound::volts::tuning`). A second row, right
//! between the steps of the first one and with the table in use, says how far
//! off it still is. Dropping the measurement ends it and leaves zero volts.
use super::{
    rig::{Plug, Rig},
    *,
};
use crate::audio::exact::Exact;
use sound::{
    pitch::Finder,
    volts::tuning::{Scale, Tuning},
};
use std::time::Instant;

/// Seconds that a step lasts, and from when on it is listened to. A gear and a
/// device that answer within that time are heard rightly.
const STEP: f64 = 0.62;
const SETTLE: f64 = 0.25;
/// Frames that are looked at for one pitch.
const LOOK: usize = 16_384;
/// Pitches that can be told well enough.
const LOW: f32 = 25.;
const HIGH: f32 = 6_000.;
/// How sure a pitch has to be, and how many of them make a table.
const SURE: f32 = 0.6;
const FEWEST: usize = 4;
/// Highest voltage that any step has.
const MOST: f32 = 8.;

/// What to measure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Task {
    pub pitch: Jack,
    /// The connector of the gate and its volts.
    pub gate: Option<(Jack, f32)>,
    pub back: Jack,
    /// Volts at full scale.
    pub full: f32,
    pub scale: Scale,
}
impl Task {
    /// The voltages of the first row.
    fn steps(&self) -> Vec<f32> {
        let top = self.full.min(MOST);
        let all: Vec<f32> = match self.scale.hertz {
            true => (0..12).map(|n| 0.25 * (n as f32 / 2.).xexp2()).collect(),
            false => (-2..=10).map(|n| n as f32 * 0.5).collect(),
        };
        all.into_iter().filter(|v| v.abs() <= top).collect()
    }
}
/// What was measured.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub points: Vec<[f32; 2]>,
    /// Largest error in cents over the range, as it was and with the table.
    pub before: f32,
    pub after: f32,
}

enum Stage {
    /// Until both ways are in step.
    Wait,
    Listen {
        player: Arc<Stats>,
        _plug: Plug,
    },
    Think(mpsc::Receiver<Vec<Option<f32>>>),
}
/// A measurement under way.
pub struct Calibration {
    task: Task,
    rig: Rig,
    line: takes::Line,
    drain: takes::Drain,
    heard: Vec<f32>,
    /// The volts of the row that is played now, and those that its steps
    /// should be worth. The second one has a table.
    row: Vec<f32>,
    want: Vec<f32>,
    first: Option<(Vec<[f32; 2]>, f32)>,
    began: Instant,
    stage: Option<Stage>,
}
impl Calibration {
    pub fn start(rig: &Rig, task: Task) -> Result<Self> {
        let shape = rig.output()?;
        let gate = task.gate.map(|g| g.0);
        for out in std::iter::once(task.pitch).chain(gate) {
            ensure!(
                out.there(shape.channels),
                "Output {out} is not there. This device has {channels}",
                out = out.label(),
                channels = shape.channels
            );
        }
        let mut line = takes::Line::through(rig, task.back.last() + 1, Rate::FILE)?;
        ensure!(
            line.rate == shape.rate,
            "Input and output run at different rates"
        );
        let row = task.steps();
        let room = (STEP * (row.len() + 4) as f64 * shape.rate as f64) as usize;
        let drain = line.overhear(vec![task.back.first()], room)?;
        Ok(Self {
            rig: rig.clone(),
            line,
            drain,
            heard: vec![],
            want: row.clone(),
            row,
            first: None,
            began: Instant::now(),
            stage: Some(Stage::Wait),
            task,
        })
    }
    /// How much of it is done, from 0 to 1.
    pub fn progress(&self) -> f32 {
        let part = match &self.stage {
            Some(Stage::Listen { player, .. }) => {
                let all = STEP * self.row.len() as f64 * self.line.rate as f64;
                (player.frames.load(Relaxed) as f64 / all).min(1.) as f32
            }
            Some(Stage::Think(_)) => 1.,
            _ => 0.,
        };
        (part + if self.first.is_some() { 1. } else { 0. }) / 2.
    }
    /// Go on. Some once there is a result.
    pub fn poll(&mut self) -> Option<Result<Found>> {
        self.step().transpose()
    }
    fn play(&self) -> Result<Stage> {
        let rate = self.line.rate as f64;
        let each = (STEP * rate) as usize;
        let gate = self.task.gate;
        let width = 1 + usize::from(gate.is_some());
        let (mut tx, rx) = RingBuffer::new(each * self.row.len() * width);
        for volts in &self.row {
            for _ in 0..each {
                let _ = tx.push([(volts / self.task.full).clamp(-1., 1.); 2]);
                if let Some((_, volts)) = gate {
                    let _ = tx.push([(volts / self.task.full).clamp(-1., 1.); 2]);
                }
            }
        }
        drop(tx);
        let player: Arc<Stats> = Default::default();
        let speaker = Speaker::new(rx, player.clone(), width);
        let mut feeds = vec![Feed::Volts(self.task.pitch)];
        feeds.extend(gate.map(|g| Feed::Volts(g.0)));
        let plug = self.rig.play(speaker, feeds, false, vec![])?;
        Ok(Stage::Listen {
            player,
            _plug: plug,
        })
    }
    /// The pitch of every step, as a key.
    fn think(&self, from: i64) -> Stage {
        let rate = self.line.rate as f64;
        let part = |n: usize| {
            let at = from + ((n as f64 * STEP + SETTLE) * rate) as i64;
            let at = at.max(0) as usize;
            self.heard.get(at..at + LOOK).map(<[f32]>::to_vec)
        };
        let parts: Vec<_> = (0..self.row.len()).map(part).collect();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut finder = Finder::new(LOOK, Rate::FILE);
            let scale = rate as f32 / Rate::FILE.f32();
            let one = |x: Option<Vec<f32>>| {
                let x = x?;
                let found = finder.find(|i| x[i], LOW / scale, HIGH / scale)?;
                let hz = found.hz * scale;
                (found.sure >= SURE).then(|| 69. + 12. * (hz / 440.).xlog2())
            };
            let _ = tx.send(parts.into_iter().map(one).collect());
        });
        Stage::Think(rx)
    }
    fn step(&mut self) -> Result<Option<Found>> {
        let mut block = vec![];
        while self.drain.take(4096, &mut block) {
            self.heard.extend_from_slice(&block);
        }
        ensure!(!self.line.failed(), "The input was lost");
        let rate = self.line.rate as f64;
        let stage = match self.stage.take().context("The measurement is over")? {
            Stage::Wait => {
                let slow = self.began.elapsed() > Duration::from_secs(20);
                ensure!(!slow, "The audio device does not run");
                match self.rig.health().gap().is_some() && !self.heard.is_empty() {
                    true => self.play()?,
                    false => Stage::Wait,
                }
            }
            Stage::Listen { player, _plug } => {
                ensure!(!player.failed.load(Relaxed), "The output was lost");
                let place = || {
                    let ear = self.line.zero()? + self.drain.began()? as i64;
                    Some(player.born()? - self.rig.health().gap()? - ear)
                };
                let end = (STEP * self.row.len() as f64 * rate) as i64;
                match place() {
                    Some(from) if self.heard.len() as i64 >= from + end => self.think(from),
                    _ => Stage::Listen { player, _plug },
                }
            }
            Stage::Think(rx) => match rx.try_recv() {
                Ok(keys) => {
                    if let Some(found) = self.judge(&keys)? {
                        return Ok(Some(found));
                    }
                    self.play()?
                }
                Err(mpsc::TryRecvError::Empty) => Stage::Think(rx),
                Err(_) => bail!("The measurement failed"),
            },
        };
        self.stage = Some(stage);
        Ok(None)
    }
    /// Largest error in cents.
    fn worst(&self, keys: &[Option<f32>]) -> f32 {
        let all = self.want.iter().zip(keys);
        let all = all.filter_map(|(v, k)| Some((*k)? - self.task.scale.key(*v)));
        all.fold(0., |a, x| (x * 100.).abs().max(a))
    }
    /// Make the table and the second row from the first one, or say what the
    /// second one has shown.
    fn judge(&mut self, keys: &[Option<f32>]) -> Result<Option<Found>> {
        let scale = self.task.scale;
        if let Some((points, before)) = self.first.take() {
            let known = keys.iter().filter(|k| k.is_some()).count();
            ensure!(
                known * 2 > keys.len(),
                "The gear did not answer a second time. Nothing was changed"
            );
            return Ok(Some(Found {
                points,
                before,
                after: self.worst(keys),
            }));
        }
        let mut points: Vec<[f32; 2]> = vec![];
        for (volts, key) in self.row.iter().zip(keys) {
            let Some(key) = key else { continue };
            let ideal = scale.volts(*key);
            // Where an oscillator is at its end it does not rise any more.
            if points.last().is_none_or(|p| ideal > p[0] + 1e-3) {
                points.push([ideal, *volts]);
            }
        }
        ensure!(
            points.len() >= FEWEST,
            "No steady tone that rises with the voltage came back. Check the cables, the ports \
             and that the gear plays one plain tone"
        );
        let before = self.worst(keys);
        let table = Tuning {
            name: String::new(),
            points: points.clone(),
        };
        let between = points.windows(2).map(|w| (w[0][0] + w[1][0]) / 2.);
        self.want = between.collect();
        self.row = self.want.iter().map(|v| table.correct(*v)).collect();
        self.first = Some((points, before));
        Ok(None)
    }
}
