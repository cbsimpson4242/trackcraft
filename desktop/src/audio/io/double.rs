// SPDX-License-Identifier: GPL-3.0-or-later
//! A device that is not there, for tests. It has as many channels as a test
//! wants, tells of latencies, can carry its outputs back to its inputs after a
//! while, and can break, vanish, come back and change its buffer. A test says
//! when a callback happens, so nothing depends on the load of the machine.
use super::{
    rig::{Home, Intake, Open, Outlet, Parts, Shape, System, To},
    *,
};
use std::sync::{Mutex, MutexGuard};

/// Frames of the outputs that are kept at least, for a cable that a test puts in
/// later.
const KEPT: usize = 96_000;
/// What stands between the outputs and the inputs.
pub type Outside = dyn FnMut(&[f32], &mut [f32]) + Send;

pub struct Bench {
    pub outs: usize,
    pub ins: usize,
    pub rate: u32,
    pub block: usize,
    /// Frames that the device tells about, each way.
    pub late_out: u32,
    pub late_in: u64,
    /// Every input hears the output of the same number so much later, on a
    /// device that has a cable from each to each.
    pub cable: Option<usize>,
    /// Nothing answers at all.
    pub gone: bool,
    /// What the inputs hear on top, by frame and channel.
    pub air: Option<Box<dyn Fn(u64, usize) -> f32 + Send>>,
    /// Gear between the outputs and the inputs, given a frame of the one and
    /// adding to a frame of the other.
    pub gear: Option<Box<Outside>>,
    /// Everything that was played, interleaved, if a test wants it.
    pub tape: Option<Vec<f32>>,
    pub opened: usize,
    /// Whether a transport like that of a server rolls, and its frame.
    pub transport: Option<(bool, u64)>,
    /// Allocations that the callbacks have made.
    pub allocated: u64,
    outlet: Option<Home<Outlet>>,
    intake: Option<Home<Intake>>,
    health: Option<Arc<rig::Health>>,
    /// What was played last, from the frame `wire_at` on.
    wire: Vec<f32>,
    wire_at: u64,
    at: u64,
}
/// The device as a test holds it.
#[derive(Clone)]
pub struct Double(Arc<Mutex<Bench>>);
struct Hold(Arc<Mutex<Bench>>);
impl Drop for Hold {
    fn drop(&mut self) {
        let halves = {
            let mut b = self.0.lock().unwrap();
            (b.outlet.take(), b.intake.take())
        };
        drop(halves);
    }
}
impl Double {
    pub fn new(outs: usize, ins: usize) -> Self {
        Self(Arc::new(Mutex::new(Bench {
            outs,
            ins,
            rate: Rate::FILE.hz(),
            block: 128,
            late_out: 0,
            late_in: 0,
            cable: None,
            gone: false,
            air: None,
            gear: None,
            tape: None,
            opened: 0,
            transport: None,
            allocated: 0,
            outlet: None,
            intake: None,
            health: None,
            wire: vec![],
            wire_at: 0,
            at: 0,
        })))
    }
    pub fn rig(&self) -> rig::Rig {
        rig::Rig::new(Box::new(self.clone()), Default::default())
    }
    pub fn bench(&self) -> MutexGuard<'_, Bench> {
        self.0.lock().unwrap()
    }
    /// The stream breaks. The device is still there unless it is `gone`.
    pub fn fail(&self) {
        let b = self.bench();
        if let Some(h) = &b.health {
            h.stumble(To::Out);
        }
    }
    /// One callback. Returns what every channel played, interleaved.
    pub fn turn(&self) -> Vec<f32> {
        let mut b = self.bench();
        let b = &mut *b;
        let (outs, ins, n) = (b.outs, b.ins, b.block);
        let mut out = vec![0f32; n * outs];
        let Some(outlet) = &mut b.outlet else {
            return out;
        };
        if let Some(h) = &b.health {
            h.late_out.store(b.late_out, Relaxed);
        }
        b.allocated += device_tests::allocations(|| outlet.fill(&mut out));
        b.wire.extend_from_slice(&out);
        // A test may go on for as long as something else takes. Only what a
        // cable can still bring back is kept.
        let kept = b.cable.unwrap_or(0).max(KEPT) + n;
        if b.wire.len() > 2 * kept * outs {
            let old = b.wire.len() / outs - kept;
            b.wire.drain(..old * outs);
            b.wire_at += old as u64;
        }
        if let Some(tape) = &mut b.tape {
            tape.extend_from_slice(&out);
        }
        if let Some(intake) = &mut b.intake {
            let mut heard = vec![0f32; n * ins];
            for i in 0..n {
                let at = b.at + i as u64;
                for c in 0..ins {
                    let mut x = b.air.as_ref().map_or(0., |f| f(at, c));
                    if let Some(late) = b.cable.filter(|_| c < outs) {
                        let from = at.checked_sub(late as u64);
                        let from = from.and_then(|f| f.checked_sub(b.wire_at));
                        let from = from.map(|f| f as usize * outs + c);
                        x += from.and_then(|f| b.wire.get(f)).copied().unwrap_or(0.);
                    }
                    heard[i * ins + c] = x;
                }
                if let Some(gear) = &mut b.gear {
                    gear(&out[i * outs..][..outs], &mut heard[i * ins..][..ins]);
                }
            }
            let late = Some(b.late_in);
            b.allocated += device_tests::allocations(|| intake.take(&heard, late));
        }
        b.at += n as u64;
        out
    }
    /// Run callbacks until so many frames are played, each once the engine has
    /// something to play.
    pub fn run(&self, frames: usize) -> Vec<f32> {
        let mut all = vec![];
        let outs = self.bench().outs;
        while all.len() < frames * outs {
            let block = self.bench().block;
            self.wait(block);
            all.extend(self.turn());
        }
        all
    }
    /// Until every player has so many frames, or is at its end.
    pub fn wait(&self, frames: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            let mut b = self.bench();
            if b.outlet.as_mut().is_none_or(|o| o.ready(frames)) {
                return;
            }
            drop(b);
            assert!(std::time::Instant::now() < deadline, "nothing to play");
            thread::sleep(Duration::from_micros(50));
        }
    }
    /// The device frame of the next callback.
    pub fn at(&self) -> u64 {
        self.bench().at
    }
}
impl System for Double {
    fn name(&self) -> String {
        "the double".into()
    }
    fn duplex(&self) -> bool {
        true
    }
    fn open(&mut self, _: &AudioConfig, _: To, parts: &mut Parts) -> Result<Open> {
        let mut b = self.bench();
        ensure!(!b.gone, "No such device");
        let (outs, ins, rate, block) = (b.outs, b.ins, b.rate, b.block as u32);
        b.outlet = Some(parts.outlet(outs, rate, block, None));
        b.intake = (ins > 0).then(|| parts.intake(ins, rate));
        b.health = Some(parts.health.clone());
        b.opened += 1;
        (b.at, b.wire_at, b.wire) = (0, 0, vec![]);
        // The counts of the halves go on when they come back.
        let shape = |channels| Shape {
            channels,
            rate,
            block,
        };
        Ok(Open {
            output: Some(shape(outs)),
            input: (ins > 0).then(|| shape(ins)),
            _hold: Box::new(Hold(self.0.clone())),
        })
    }
    fn transport(&self) -> Option<(bool, u64)> {
        self.bench().transport
    }
    fn roll(&self, on: bool, at: Option<u64>) {
        if let Some(t) = &mut self.bench().transport {
            *t = (on, at.unwrap_or(t.1));
        }
    }
}
/// One channel of what `run` returns.
pub fn channel(all: &[f32], outs: usize, c: usize) -> Vec<f32> {
    all.iter().skip(c).step_by(outs).copied().collect()
}
