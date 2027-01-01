// SPDX-License-Identifier: GPL-3.0-or-later
//! Zones of the sampler and pads of the drum machine that are stretched as
//! clips are: they keep their length, or a length in beats, at any pitch.
//!
//! Everything that a voice needs for that is made with the program, see
//! `session/stretch/voice.rs`. A voice keeps the speed and the key that it
//! began with. What bends its pitch after that, or tunes it between two
//! semitones, is done to what the machine has made, as on tape, so it changes
//! the speed by as little as it changes the pitch.
use super::{
    dsp::TICK,
    motion::{Lens, View},
    sampler::{pace, Zone},
    Wave,
};
use crate::audio::exact::Exact;
use crate::session::{
    rate::Rate,
    stretch::{
        voice::{Ground, Kit, Player, Spec},
        Mode, Style,
    },
    tempo::Section,
};
use anyhow::Result;
use std::sync::Arc;

/// Stretched voices that one instrument can sound at once, where one in Stretch
/// counts as two. The first that was let go makes way for the next, or else the
/// oldest. One takes about 1 % of a core, and 2.4 % in Stretch, which
/// `what_a_voice_costs` measures.
pub const VOICES: usize = 16;
/// Players for the voices of these. As many as can sound may fade out while
/// others begin.
pub fn players(kits: &[Arc<Kit>]) -> usize {
    let least = kits.iter().map(|k| k.weight()).min().unwrap_or(1);
    2 * VOICES / least as usize
}
/// Tempos that a project with ramps is made ready for.
pub const TEMPOS: usize = 65;
/// How far they are apart, where that is enough of them.
const STEP: f64 = 1.01;
/// Speeds and keys of one recording together.
const MOST: usize = 4096;

/// A recording as voices hear it.
struct Long {
    wave: Wave,
    /// With its loop, and with the loop left after the first pass.
    views: [View; 2],
    /// Frame of the file that it begins with.
    start: i64,
}
impl Ground for Long {
    fn read(&self, left: bool, from: i64, out: &mut [f32]) {
        let (view, from) = (&self.views[left as usize], from - self.start);
        view.copy(&self.wave, from, out);
    }
    fn key(&self) -> Vec<i64> {
        let wave: &[f32] = &self.wave;
        let mut key = vec![wave.as_ptr() as i64, wave.len() as i64, self.start];
        key.extend(self.views[0].key());
        key
    }
    fn size(&self) -> usize {
        match &self.wave {
            Wave::Memory(x) => size_of_val::<[f32]>(x),
            // The system takes back what it has read of it whenever it has to.
            Wave::File(_) => 0,
        }
    }
}

/// The tempos that notes can begin at, in order.
pub fn tempos(bpm: f32, map: &[Section]) -> Vec<f32> {
    let steady = map.iter().all(|s| s.bpm == s.to);
    let ends = map.iter().flat_map(|s| [s.bpm.f32(), s.to.f32()]);
    let mut all: Vec<f32> = ends.chain([bpm]).collect();
    all.sort_by(f32::total_cmp);
    all.dedup();
    if steady && all.len() <= TEMPOS {
        return all;
    }
    let (low, high) = (all[0] as f64, all[all.len() - 1] as f64);
    let count = ((high / low).xln() / STEP.xln()).ceil() as usize + 1;
    let last = count.clamp(2, TEMPOS) - 1;
    (0..=last)
        .map(|i| (low * (high / low).xpowf(i as f64 / last as f64)) as f32)
        .collect()
}
/// How much longer a recording of so many frames becomes at a tempo.
pub fn ratio(beats: f32, bpm: f32, frames: u64) -> f64 {
    beats as f64 * 60. / bpm as f64 * Rate::FILE.f64() / frames.max(1) as f64
}
/// Make ready what a zone, or one slice of it, sounds like. `tune` is what the
/// instrument adds, in semitones, and `keys` are those that play it.
pub fn kit(
    z: &Zone,
    style: Style,
    wave: &Wave,
    (tune, keys): (f32, impl Iterator<Item = u8>),
    tempos: &[f32],
) -> Result<Arc<Kit>> {
    let view = View::of(z);
    let cents = |k: u8| (up(z, k as f32, tune) * 100.).round() as i32;
    let mut cents: Vec<i32> = keys.map(|k| cents(k).clamp(-LIMIT, LIMIT)).collect();
    if style.mode == Mode::Raw {
        // Its pitch follows its speed, as on tape, so the key does that.
        cents = vec![0];
    }
    cents.sort_unstable();
    cents.dedup();
    let mut ratios = vec![1.];
    if z.beats > 0. {
        let most = (MOST / cents.len().max(1)).max(1);
        let thin = tempos.len().div_ceil(most);
        let all = tempos.iter().step_by(thin);
        ratios.extend(all.map(|bpm| ratio(z.beats, *bpm, z.end - z.start)));
    }
    let start = z.start;
    let spec = Spec {
        way: (start, start + view.turn() as u64),
        round: view
            .round()
            .map(|len| (len as u64, z.leave.then(|| view.after() as u64))),
        turned: z.turned,
        style,
        cents,
        ratios,
    };
    let ground = Long {
        wave: wave.clone(),
        views: [view, view.left()],
        start: start as i64,
    };
    Kit::of(Arc::new(ground), spec)
}
/// Further than that a clip cannot be tuned either.
const LIMIT: i32 = 3600;
/// Semitones from a recording to a pitch.
pub fn up(z: &Zone, pitch: f32, tune: f32) -> f32 {
    pitch - z.root as f32 + z.cents as f32 / 100. + tune
}

/// Where a voice is in what its player makes.
#[derive(Clone, Copy, Default)]
pub struct Place {
    at: f64,
    /// Frames of the recording for each one that is heard.
    step: f64,
}
impl Place {
    /// Follow a pitch, in semitones above the recording.
    pub fn look(&mut self, player: &Player, up: f32, rate: Rate) {
        let rest = up as f64 * 100. - player.cents() as f64;
        // Sums of semitones are only so exact.
        let bent = match rest.abs() < 0.01 {
            true => 1.,
            false => (rest / 1200.).clamp(-4., 4.).xexp2(),
        };
        self.step = bent * pace(rate);
    }
    /// Frames that nobody hears. What they would have needed is made, so that
    /// a loop goes on from there as if they had been heard.
    pub fn skip(&mut self, player: &mut Player, frames: u64) {
        self.at += frames as f64 * self.step;
        let half = Lens::new(self.step).half();
        let (from, to) = (self.at.floor() as i64 - half, self.at.ceil() as i64 + half);
        let _ = player.fill(from.max(0) as u64, to as u64);
    }
    /// Add what is heard. `rush` is how much faster these frames are.
    pub fn play(&mut self, player: &mut Player, rush: f64, out: &mut [[f32; 2]]) {
        let step = self.step * rush;
        let lens = Lens::new(step);
        let half = lens.half();
        for out in out.chunks_mut(TICK) {
            let first = self.at.floor() as i64;
            let last = (self.at + step * out.len() as f64).ceil() as i64;
            let from = (first - half).max(0) as u64;
            // A machine that fails leaves silence.
            let _ = player.fill(from, (last + half) as u64);
            if step == 1. && self.at == first as f64 {
                for (i, y) in out.iter_mut().enumerate() {
                    let f = player.frame(first + i as i64);
                    *y = [y[0] + f[0], y[1] + f[1]];
                }
                self.at += out.len() as f64;
            } else {
                for y in out.iter_mut() {
                    let f = lens.gather(self.at, |i| player.frame(i));
                    *y = [y[0] + f[0], y[1] + f[1]];
                    self.at += step;
                }
            }
            let _ = player.spread(self.at as u64, (step * out.len() as f64).ceil() as u64);
        }
    }
}
/// Frames that a kit can sound for, where its key is so many semitones above
/// the recording and it is bent down by `low`. None if it goes on.
pub fn length(kit: &Kit, (up, low): (f32, f32), rate: Rate) -> Option<u64> {
    let rest = up - kit.cents(up * 100.) as f32 / 100.;
    let slow = ((rest + low.min(0.) - 1.) as f64 / 12.).xexp2() * pace(rate);
    Some((kit.lasts()? as f64 / slow).ceil() as u64)
}
