// SPDX-License-Identifier: GPL-3.0-or-later
//! Wavetables that a project brings along: single cycles in a row, out of a
//! file or cut from a recording.
//!
//! What is kept is the cycles themselves, in 16 bits. A project writes them
//! beside its settings, and behind them once they are long, as it does with the
//! states of plug-ins. To play one, every cycle is taken apart into harmonics
//! and put together again without those that are too high for a register. That
//! happens where a patch is made ready, never in the audio callback, and every
//! place that uses the same cycles shares the outcome.
use super::{
    modular::dsp::{self, Harmonics, Table},
    modulation::Modulators,
    plugins::{State, Store},
};
use crate::audio::exact::Exact;
use crate::session::{decode, Session};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    f64::consts::TAU,
    path::Path,
    sync::{Arc, Mutex},
};

mod cut;
#[allow(unused_imports)] // Classic cuts none.
pub use cut::{cut, CYCLES};

/// Most cycles of a table.
pub const MOST: usize = 256;
/// Shortest and longest cycle, in samples.
pub const SHORTEST: usize = 16;
pub const LONGEST: usize = 8192;
/// Most samples of all cycles together.
const ROOM: usize = MOST * 2048;
/// Harmonics that are kept of a cycle.
pub const RICH: usize = 512;
/// Lengths that files of cycles usually have.
pub const USUAL: [usize; 2] = [2048, 256];

/// Where one cycle of a file ends and the next begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Cycles of so many samples.
    Row(usize),
    /// The whole file is one.
    Single,
}
impl Layout {
    /// What a file most likely is. Rows of 2048 can be rows of 256 as well.
    /// They are if each part of 256 is much like the next one.
    pub fn guess(pcm: &[f32]) -> Self {
        let samples = pcm.len();
        let fits = |n: &&usize| samples >= **n && samples.is_multiple_of(**n);
        match USUAL.iter().find(fits) {
            Some(2048) if alike(pcm, 256) > 0.85 => Self::Row(256),
            Some(n) => Self::Row(*n),
            None if samples <= LONGEST => Self::Single,
            None => Self::Row(USUAL[0]),
        }
    }
}

/// How much sound is like itself so many samples later, up to 1.
fn alike(pcm: &[f32], lag: usize) -> f64 {
    let (mut same, mut all) = (0f64, 1e-12f64);
    for (a, b) in pcm.iter().zip(&pcm[lag.min(pcm.len())..]) {
        same += (*a * *b) as f64;
        all += (*a * *a + *b * *b) as f64 / 2.;
    }
    same / all
}

/// The cycles of one table.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Own {
    pub name: String,
    /// Samples in one cycle.
    size: u16,
    data: State,
}
impl Own {
    /// `pcm` has one cycle after the other. A rest that is too short for one is
    /// left out, and of more than fit, some are left out evenly.
    pub fn new(name: &str, pcm: &[f32], size: usize) -> Result<Self> {
        ensure!(
            (SHORTEST..=LONGEST).contains(&size),
            "A cycle has {SHORTEST} to {LONGEST} samples"
        );
        let count = pcm.len() / size;
        ensure!(count > 0, "There is not one whole cycle of {size} samples");
        let most = count.min(MOST).min(ROOM / size);
        let place = |i: usize| match most {
            1 => 0,
            _ => (i * (count - 1) + (most - 1) / 2) / (most - 1),
        };
        let cycles = (0..most).map(|i| &pcm[place(i) * size..][..size]);
        let peak = cycles.clone().flatten().try_fold(0f32, |a, x| {
            ensure!(x.is_finite(), "Damaged audio");
            Ok(a.max(x.abs()))
        })?;
        ensure!(peak > 1e-6, "These cycles are silent");
        let fit = |x: &f32| (*x as f64 * 32767. / peak as f64).round() as i16;
        let bytes: Vec<u8> = cycles
            .flatten()
            .flat_map(|x| fit(x).to_le_bytes())
            .collect();
        let name: String = name.trim().chars().take(40).collect();
        Ok(Self {
            name: if name.is_empty() {
                "Wavetable".into()
            } else {
                name
            },
            size: size as u16,
            data: State::new(&bytes),
        })
    }
    /// Samples in one cycle.
    pub fn size(&self) -> usize {
        self.size as usize
    }
    /// Cycles, or none if the file it was in is damaged.
    pub fn cycles(&self) -> usize {
        let bytes = self.data.bytes().map_or(0, <[u8]>::len);
        bytes / 2 / self.size().max(1)
    }
    /// Whether a project may have it. What it holds may still be damaged or
    /// not there yet.
    pub fn valid(&self) -> bool {
        self.name.chars().count() <= 80
            && (SHORTEST..=LONGEST).contains(&self.size())
            && self.cycles() <= MOST
            && self.data.bytes().map_or(0, <[u8]>::len) <= ROOM * 2
    }
    /// One cycle, from -1 to 1.
    pub fn cycle(&self, i: usize) -> Vec<f32> {
        let bytes = self.data.bytes().unwrap_or_default();
        let all = bytes.chunks_exact(2).skip(i * self.size());
        all.take(self.size())
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.)
            .collect()
    }
    /// A place in a cycle by the shares of both ways, for drawing.
    pub fn look(&self, cycle: usize, t: f32) -> f32 {
        let bytes = self.data.bytes().unwrap_or_default();
        let at = (t.rem_euclid(1.) * self.size() as f32) as usize % self.size().max(1);
        let at = (cycle * self.size() + at) * 2;
        match bytes.get(at..at + 2) {
            Some(b) => i16::from_le_bytes([b[0], b[1]]) as f32 / 32767.,
            None => 0.,
        }
    }
    /// What plays it. None if it is damaged.
    pub fn table(&self) -> Option<Arc<Table>> {
        /// Numbers that tables nobody plays may take: 256 megabytes.
        const KEPT: usize = 64 << 20;
        static MADE: Mutex<Vec<(Own, Arc<Table>)>> = Mutex::new(vec![]);
        let count = self.cycles();
        if count == 0 {
            return None;
        }
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        let same = |o: &Own| o.size == self.size && o.data == self.data;
        if let Some(i) = made.iter().position(|(o, _)| same(o)) {
            // The last one used is the last to go.
            let found = made.remove(i);
            made.push(found);
        } else {
            let all: Vec<Harmonics> = (0..count).map(|i| harmonics(&self.cycle(i))).collect();
            let table = Table::new(&all, false, (16, 8192));
            made.push((self.clone(), Arc::new(table)));
            let mut left = KEPT;
            let keep = made.iter().rev().take_while(|(_, t)| {
                let fits = left >= t.size();
                left = left.saturating_sub(t.size());
                fits
            });
            let gone = made.len() - keep.count().max(1);
            made.drain(..gone);
        }
        made.last().map(|(_, t)| t.clone())
    }
}

/// Take a cycle of any length apart.
pub fn harmonics(cycle: &[f32]) -> Harmonics {
    let n = cycle.len();
    let top = (n.saturating_sub(1) / 2).clamp(1, RICH);
    let (mut s, mut c) = (vec![0.; top + 1], vec![0.; top + 1]);
    if n.is_power_of_two() {
        let mut re: Vec<f64> = cycle.iter().map(|x| *x as f64).collect();
        let mut im = vec![0.; n];
        dsp::fft(&mut re, &mut im, -1.);
        for h in 1..=top {
            (s[h], c[h]) = (-2. * im[h] / n as f64, 2. * re[h] / n as f64);
        }
        return (s, c);
    }
    let sine: Vec<f64> = (0..n).map(|i| (TAU * i as f64 / n as f64).xsin()).collect();
    let cosine: Vec<f64> = (0..n).map(|i| (TAU * i as f64 / n as f64).xcos()).collect();
    for h in 1..=top {
        let mut at = 0;
        for x in cycle {
            s[h] += *x as f64 * sine[at];
            c[h] += *x as f64 * cosine[at];
            at = (at + h) % n;
        }
        (s[h], c[h]) = (s[h] * 2. / n as f64, c[h] * 2. / n as f64);
    }
    (s, c)
}

/// The samples of a file as they are, both sides together, at its own rate.
pub fn read(path: &Path) -> Result<(Vec<f32>, u32)> {
    const LONG: usize = 1 << 24;
    let source = decode::open(path)?;
    let mut source = source.context("Wavetables come from WAV, AIFF or FLAC files")?;
    let (channels, rate) = (source.info().channels.max(1), source.info().rate);
    let (mut out, mut part) = (vec![], vec![]);
    while source.read(&mut part)? > 0 {
        let sides = channels.min(2);
        let frames = part.chunks_exact(channels);
        out.extend(frames.map(|f| f[..sides].iter().sum::<f32>() / sides as f32));
        part.clear();
        ensure!(out.len() <= LONG, "This file is too long for a wavetable");
    }
    Ok((out, rate))
}
/// Make a table of a file. Without a layout the file tells which it is.
pub fn import(path: &Path, layout: Option<Layout>) -> Result<Own> {
    let (pcm, _) = read(path)?;
    ensure!(pcm.len() >= SHORTEST, "This file is too short for a cycle");
    let size = match layout.unwrap_or_else(|| Layout::guess(&pcm)) {
        Layout::Row(n) => n,
        Layout::Single => {
            let n = pcm.len();
            ensure!(n <= LONGEST, "One cycle has {LONGEST} samples at most");
            n
        }
    };
    Own::new(&decode::stem(path), &pcm, size)
}

/// Cycles that were seen already, for tables with the same ones to share.
#[derive(Default)]
pub struct Shared(Vec<State>);
impl Shared {
    pub fn share(&mut self, w: &mut Own) {
        match self.0.iter().find(|x| **x == w.data) {
            Some(x) => w.data = x.clone(),
            None => self.0.push(w.data.clone()),
        }
    }
}

impl Session {
    /// Tables with the same cycles share them, wherever they came from, and so
    /// the project file has them once.
    pub fn share_waves(&mut self) {
        let mut known = Shared::default();
        self.waves_mut(&mut |w| known.share(w));
    }
    /// Every wavetable of its own that something in the project uses.
    pub fn waves_mut(&mut self, f: &mut dyn FnMut(&mut Own)) {
        for l in self.tracks.iter_mut().map(|t| &mut t.lane) {
            lane_waves(l, f);
        }
        for b in &mut self.routing.buses {
            movers(&mut b.modulation, f);
        }
    }
    /// The same to look at, each once.
    pub fn waves(&self) -> Vec<&Own> {
        let mut out: Vec<&Own> = vec![];
        let lanes = self.tracks.iter().flat_map(|t| t.lane.lanes());
        let all = lanes.flat_map(|l| {
            let own = l.sequence.iter().filter_map(|q| q.patch.as_ref());
            let effects = l.sequence.iter().flat_map(|q| q.fx.all());
            let patches = effects.filter_map(|d| Some(d.patch.as_ref()?.patch()));
            let nodes = std::iter::once(&l.modular).chain(patches);
            own.flat_map(|p| p.waves.iter().flatten())
                .chain(nodes.flat_map(|p| p.nodes.iter().filter_map(|n| n.waves.as_ref())))
                .chain(l.modulation.list.iter().filter_map(|m| m.waves.as_ref()))
        });
        let buses = self.routing.buses.iter().flat_map(|b| &b.modulation.list);
        for w in all.chain(buses.filter_map(|m| m.waves.as_ref())) {
            if !out.contains(&w) {
                out.push(w);
            }
        }
        out
    }
}
/// Those of one track, with every chain of its instrument containers.
pub fn lane_waves(l: &mut crate::session::Lane, f: &mut dyn FnMut(&mut Own)) {
    l.lanes_mut(&mut |l| own_waves(l, f));
}
/// Those of one chain, without the chains in it.
pub fn own_waves(l: &mut crate::session::Lane, f: &mut dyn FnMut(&mut Own)) {
    let own = l.sequence.iter_mut().filter_map(|q| q.patch.as_mut());
    own.flat_map(|p| p.waves.iter_mut().flatten())
        .for_each(&mut *f);
    node_waves(&mut l.modular, f);
    movers(&mut l.modulation, f);
    let effects = l.sequence.iter_mut().map(|q| &mut q.fx);
    effects.for_each(|fx| fx.each_mut(&mut |d| effect_waves(d, f)));
}
/// Those of the modules of a patch.
pub fn node_waves(p: &mut super::modular::Patch, f: &mut dyn FnMut(&mut Own)) {
    let nodes = p.nodes.iter_mut();
    nodes.filter_map(|n| n.waves.as_mut()).for_each(f);
}
/// Those of a note effect, without what is inside of it.
pub fn effect_waves(d: &mut crate::session::notefx::Device, f: &mut dyn FnMut(&mut Own)) {
    d.patch.iter_mut().for_each(|p| p.waves_mut(f));
}
/// Those of modulators.
pub fn movers(all: &mut Modulators, f: &mut dyn FnMut(&mut Own)) {
    let list = all.list.iter_mut();
    list.filter_map(|m| m.waves.as_mut()).for_each(f);
}
/// Take long ones out of what a project file begins with, or put them back.
pub fn store(store: &mut Store, w: &mut Own) {
    store.put(&mut w.data);
}
pub fn restore(store: &Store, w: &mut Own) {
    store.take(&mut w.data);
}

#[cfg(test)]
mod tests;
