// SPDX-License-Identifier: GPL-3.0-or-later
//! Several recordings in one Sample module, laid over keys and velocities by
//! the zones of the sampler.
use super::sample::Sample;
use crate::audio::instruments::Zone;
use crate::lang::Context;
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Most zones, and most stored numbers of all recordings together: twenty
/// seconds of stereo, or twice as much in mono.
pub const MAX_ZONES: usize = 128;
pub const MAX_NUMBERS: usize = crate::session::RATE as usize * 2 * 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Many {
    /// `Zone::sample` is a place in `sounds`.
    pub zones: Vec<Zone>,
    pub sounds: Vec<Sample>,
}
impl Many {
    /// Take over the zones of a sampler. `read` gives the stereo frames of one
    /// of its samples, from the first number to the second.
    pub fn take(
        zones: &[Zone],
        rate: u32,
        mut read: impl FnMut(u16, u64, u64) -> Result<Vec<f32>>,
    ) -> Result<Self> {
        ensure!(!zones.is_empty(), "This sampler is empty");
        ensure!(
            zones.len() <= MAX_ZONES,
            "This sampler has more than {MAX_ZONES} zones",
            MAX_ZONES);
        let mut out = Self {
            zones: vec![],
            sounds: vec![],
        };
        // Only what is played of each sample comes along.
        let mut parts: Vec<(u16, u64, u64)> = vec![];
        for z in zones {
            match parts.iter_mut().find(|p| p.0 == z.sample) {
                Some(p) => (p.1, p.2) = (p.1.min(z.start), p.2.max(z.end)),
                None => parts.push((z.sample, z.start, z.end)),
            }
        }
        let mut numbers = 0;
        for (sample, from, to) in &parts {
            let s = Sample::cut(&read(*sample, *from, *to)?, rate, MAX_NUMBERS)?;
            numbers += s.numbers();
            ensure!(
                numbers <= MAX_NUMBERS,
                "These samples are longer than twenty seconds together"
            );
            out.sounds.push(s);
        }
        for z in zones {
            let at = parts.iter().position(|p| p.0 == z.sample);
            let at = at.context("Missing sample")?;
            let from = parts[at].1;
            let mut z = z.clone();
            // What has no place here goes back to what every zone has.
            let mut new = Zone::new(z.name.clone(), at as u16, z.end - from, z.root);
            new.start = z.start - from;
            new.repeat = z.repeat.map(|(a, b)| (a - from, b - from));
            (new.low, new.high, new.soft, new.loud) = (z.low, z.high, z.soft, z.loud);
            (new.turn, new.cents, new.gain, new.pan) = (z.turn, z.cents, z.gain, z.pan);
            (new.once, new.bounce) = (z.once, z.bounce);
            new.name = std::mem::take(&mut z.name);
            out.zones.push(new);
        }
        ensure!(out.valid(), "This sampler cannot be used here");
        Ok(out)
    }
    pub(super) fn valid(&self) -> bool {
        (1..=MAX_ZONES).contains(&self.zones.len())
            && self.sounds.iter().all(|s| s.valid() && s.zones().is_none())
            && self.sounds.iter().map(Sample::numbers).sum::<usize>() <= MAX_NUMBERS
            && self.zones.iter().all(|z| {
                let sound = self.sounds.get(z.sample as usize);
                z.valid() && sound.is_some_and(|s| z.start < s.frames() as u64)
            })
    }
    /// The zone that answers a note. Where several take turns, a number from
    /// -1 to 1 chooses among them.
    pub(super) fn pick(&self, key: u8, velocity: u8, draw: f32) -> Option<usize> {
        let mine = || {
            let all = self.zones.iter().enumerate();
            all.filter(move |(_, z)| z.holds(key, velocity))
        };
        let count = mine().count();
        let at = ((draw + 1.) * 0.5 * count as f32) as usize;
        let turns = mine().all(|(_, z)| z.turn > 0);
        // Layers that lie over each other are not mixed: the first one plays.
        mine()
            .nth(if turns { at.min(count.max(1) - 1) } else { 0 })
            .map(|(i, _)| i)
    }
}
