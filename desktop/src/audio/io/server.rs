// SPDX-License-Identifier: GPL-3.0-or-later
//! The program as a client of a sound server with the JACK interface.
//!
//! The server decides about the rate and the buffer, and both ways happen in
//! one callback, so what goes out and what comes in are in step by themselves.
//! The client stays there while nothing plays, for others to connect to. When
//! the server ends, the rig is told and looks for it again until it is back.
use crate::lang::say;
use super::{
    ports::MOST,
    rig::{Health, Home, Intake, Open, Outlet, Parts, Shape, System, To},
    *,
};
use std::sync::{Mutex, MutexGuard};
use trackcraft_native::server::{Calls, Duplex, Visit, Work};

/// The name that others see.
const NAME: &str = "trackcraft";
/// Channels where the server knows of no sound card.
const FEW: usize = 2;

struct Halves {
    outlet: Home<Outlet>,
    intake: Option<Home<Intake>>,
    health: Arc<Health>,
}
impl Work for Halves {
    fn work(&mut self, out: &mut [f32], heard: &[f32]) {
        self.outlet.fill(out);
        if let Some(intake) = &mut self.intake {
            // The server counts from the start of the block.
            let late = self.health.late_in.load(Relaxed);
            intake.take(heard, Some(late as u64));
        }
    }
}
type Link = Arc<Mutex<Option<Duplex<Halves>>>>;
fn locked(link: &Link) -> MutexGuard<'_, Option<Duplex<Halves>>> {
    link.lock().unwrap_or_else(|e| e.into_inner())
}
/// Closes the client.
struct Hold(Link);
impl Drop for Hold {
    fn drop(&mut self) {
        let link = locked(&self.0).take();
        drop(link);
    }
}

#[derive(Default)]
pub struct Server {
    /// Functions of the library, once it is loaded. A test brings its own.
    calls: Option<Calls>,
    link: Link,
    health: Option<Arc<Health>>,
    xruns: u64,
    buffer: u32,
}
impl Server {
    pub fn new() -> Self {
        Self::default()
    }
    #[cfg(test)]
    pub fn with(calls: Calls) -> Self {
        Self {
            calls: Some(calls),
            ..Self::default()
        }
    }
    fn calls(&mut self) -> Result<Calls> {
        if let Some(calls) = self.calls {
            return Ok(calls);
        }
        let calls = Calls::load().map_err(|e| anyhow!("{e}", e))?;
        self.calls = Some(calls);
        Ok(calls)
    }
}
fn visit(calls: Calls) -> Result<Visit> {
    Visit::new(calls, NAME).map_err(|e| anyhow!("{e}", e))
}
fn wanted(cards: usize, chosen: u16) -> usize {
    match chosen {
        0 => cards.max(FEW),
        n => n as usize,
    }
    .min(MOST)
}
/// How many ports the client has, or would have.
pub fn count(input: bool, config: &AudioConfig) -> Result<usize> {
    let chosen = if input { config.ins } else { config.outs };
    if chosen > 0 {
        return Ok(wanted(0, chosen));
    }
    let calls = Calls::load().map_err(|e| anyhow!("{e}", e))?;
    let (outs, ins) = visit(calls)?.cards();
    Ok(wanted(if input { ins.len() } else { outs.len() }, 0))
}
/// `in_1`, with the name that the user gave it.
fn names(word: &str, side: &Side, count: usize) -> Vec<String> {
    let name = |c: usize| match side.named(Jack::Mono(c as u8)) {
        Some(own) => format!("{word}_{} {}", c + 1, own.replace(':', " ")),
        None => format!("{word}_{}", c + 1),
    };
    (0..count).map(name).collect()
}
impl System for Server {
    fn name(&self) -> String {
        say("the JACK server").into()
    }
    fn duplex(&self) -> bool {
        true
    }
    fn stays(&self) -> bool {
        true
    }
    fn open(&mut self, config: &AudioConfig, _: To, parts: &mut Parts) -> Result<Open> {
        let visit = visit(self.calls()?)?;
        let (rate, block) = (visit.rate, visit.buffer);
        ensure!(
            (8_000..=768_000).contains(&rate),
            "The server runs at a rate that cannot be used"
        );
        let (to, from) = visit.cards();
        let outs = wanted(to.len(), config.outs);
        let ins = wanted(from.len(), config.ins);
        let halves = Halves {
            outlet: parts.outlet(outs, rate, block, None),
            intake: Some(parts.intake(ins, rate)),
            health: parts.health.clone(),
        };
        let client = visit
            .run(
                &names("out", parts.outputs, outs),
                &names("in", parts.inputs, ins),
                halves,
            )
            .map_err(|e| anyhow!("{e}", e))?;
        let late = client.latency();
        parts.health.late_out.store(late.0, Relaxed);
        parts.health.late_in.store(late.1, Relaxed);
        self.health = Some(parts.health.clone());
        (self.xruns, self.buffer) = (0, block);
        *locked(&self.link) = Some(client);
        let shape = |channels| Shape {
            channels,
            rate,
            block,
        };
        Ok(Open {
            output: Some(shape(outs)),
            input: Some(shape(ins)),
            _hold: Box::new(Hold(self.link.clone())),
        })
    }
    fn news(&mut self) -> Option<String> {
        let link = locked(&self.link);
        let (client, health) = (link.as_ref()?, self.health.as_ref()?);
        let news = &client.news;
        if news.gone.load(Relaxed) || news.rate.load(Relaxed) != client.rate {
            // Opened again at the next look, or lost.
            health.stumble(To::Out);
            return None;
        }
        let xruns = news.xruns.load(Relaxed);
        (self.xruns..xruns).for_each(|_| health.drop_out());
        self.xruns = xruns;
        let late = client.latency();
        health.late_out.store(late.0, Relaxed);
        health.late_in.store(late.1, Relaxed);
        let buffer = news.buffer.load(Relaxed);
        if std::mem::replace(&mut self.buffer, buffer) != buffer {
            client.remeasure();
            return Some(told!("The server's buffer is now {buffer} samples", buffer));
        }
        None
    }
    fn transport(&self) -> Option<(bool, u64)> {
        let link = locked(&self.link);
        let client = link.as_ref()?;
        let (rolls, frame) = client.transport();
        Some((rolls, elapsed(frame as u64, client.rate, Rate::FILE.hz())))
    }
    fn roll(&self, on: bool, at: Option<u64>) {
        let link = locked(&self.link);
        let Some(client) = link.as_ref() else { return };
        if let Some(at) = at {
            let frame = at as f64 * client.rate as f64 / Rate::FILE.f64();
            client.locate(frame.round().min(u32::MAX as f64) as u32);
        }
        client.roll(on);
    }
}
