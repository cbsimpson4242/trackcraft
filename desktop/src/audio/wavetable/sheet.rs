// SPDX-License-Identifier: GPL-3.0-or-later
//! What the table page does to a table. Every change gives a new table and
//! leaves the old one alone, so that a step can be undone.
//!
//! A cycle that nobody touched keeps its numbers. How loud the whole table is
//! says nothing, since it is brought to full scale where it is played, but how
//! loud its cycles are among each other does.
use super::*;

/// Samples in a cycle of a table that begins here.
pub const SIZE: usize = 2048;
/// Harmonics that the page shows as bars.
pub const BARS: usize = 128;

/// How what lies between two cycles is filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Each sample goes straight from one to the other.
    Crossfade,
    /// The level of each harmonic goes straight from one to the other, and its
    /// phase turns the shorter way round.
    Spectrum,
}

/// One cycle of these harmonics.
pub(super) fn cycle((s, c): &Harmonics, size: usize) -> Vec<f32> {
    let top = s.len().min(size.div_ceil(2));
    if size.is_power_of_two() {
        let (mut re, mut im) = (vec![0.; size], vec![0.; size]);
        for h in 1..top {
            (re[h], im[h]) = (c[h], -s[h]);
        }
        dsp::fft(&mut re, &mut im, 1.);
        return re.iter().map(|x| *x as f32).collect();
    }
    let turn = |i: usize| TAU * i as f64 / size as f64;
    let turns: Vec<(f64, f64)> = (0..size).map(|i| turn(i).xsin_cos()).collect();
    let mut out = vec![0f64; size];
    for h in 1..top {
        let mut at = 0;
        for y in &mut out {
            *y += s[h] * turns[at].0 + c[h] * turns[at].1;
            at = (at + h) % size;
        }
    }
    out.iter().map(|x| *x as f32).collect()
}
/// Less than half of the smallest step of 16 bits is the rounding of the cycle
/// and no harmonic of it.
const NOTHING: f64 = 1e-5;
/// Level and phase of a harmonic, the phase as a share of its own turn from
/// where a sine begins.
pub fn polar((s, c): &Harmonics, h: usize) -> (f64, f64) {
    let (s, c) = (s.get(h).copied(), c.get(h).copied());
    let (s, c) = (s.unwrap_or(0.), c.unwrap_or(0.));
    let level = s.xhypot(c);
    match level < NOTHING {
        true => (0., 0.),
        false => (level, (c.xatan2(s) / TAU).rem_euclid(1.)),
    }
}
/// Turn a cycle by so much of itself.
fn turned((s, c): &Harmonics, by: f64) -> Harmonics {
    let turn = |h: usize| (TAU * (h as f64 * by).rem_euclid(1.)).xsin_cos();
    (0..s.len())
        .map(|h| {
            let (sin, cos) = turn(h);
            (s[h] * cos - c[h] * sin, c[h] * cos + s[h] * sin)
        })
        .unzip()
}

/// A cycle that is no louder than full scale. It is turned down by itself, as
/// `Own::of` would turn down all of the table with it.
fn held(mut cycle: Vec<f32>) -> Vec<f32> {
    let peak = cycle.iter().fold(1f32, |a, x| a.max(x.abs()));
    if peak > 1. {
        cycle.iter_mut().for_each(|x| *x /= peak);
    }
    cycle
}
impl Own {
    /// One sine, to begin with.
    pub fn sine(name: &str) -> Result<Self> {
        let one: Harmonics = (vec![0., 1.], vec![0., 0.]);
        Self::of(name, SIZE, &[cycle(&one, SIZE)])
    }
    /// These cycles as they are. Only if one of them leaves full scale, all
    /// get softer by the same.
    pub fn of(name: &str, size: usize, cycles: &[Vec<f32>]) -> Result<Self> {
        ensure!(
            (SHORTEST..=LONGEST).contains(&size) && cycles.iter().all(|c| c.len() == size),
            "A cycle has {SHORTEST} to {LONGEST} samples",
            SHORTEST,
            LONGEST);
        let most = MOST.min(ROOM / size);
        ensure!(!cycles.is_empty(), "A table has one cycle at least");
        ensure!(
            cycles.len() <= most,
            "A table of this length has {most} cycles at most",
            most);
        let peak = cycles.iter().flatten().try_fold(0f32, |a, x| {
            ensure!(x.is_finite(), "Damaged audio");
            Ok(a.max(x.abs()))
        })?;
        ensure!(peak > 1e-4, "The whole table would be silent");
        let gain = 32767. / f64::from(peak.max(1.));
        let bytes: Vec<u8> = (cycles.iter().flatten())
            .flat_map(|x| ((*x as f64 * gain).round() as i16).to_le_bytes())
            .collect();
        let mut out = Self {
            name: String::new(),
            size: size as u16,
            data: State::new(&bytes),
        };
        out.call(name);
        Ok(out)
    }
    pub fn call(&mut self, name: &str) {
        self.name = name.trim().chars().take(40).collect();
        if self.name.is_empty() {
            self.name = say("Wavetable").into();
        }
    }
    /// Most cycles that it can have.
    pub fn room(&self) -> usize {
        MOST.min(ROOM / self.size().max(1))
    }
    fn all(&self) -> Result<Vec<Vec<f32>>> {
        let n = self.cycles();
        ensure!(n > 0, "This table is damaged");
        Ok((0..n).map(|i| self.cycle(i)).collect())
    }
    fn change(&self, f: impl FnOnce(&mut Vec<Vec<f32>>) -> Result<()>) -> Result<Self> {
        let mut all = self.all()?;
        f(&mut all)?;
        Self::of(&self.name, self.size(), &all)
    }
    fn there(&self, i: usize) -> Result<()> {
        ensure!(i < self.cycles(), "This cycle is not there");
        Ok(())
    }

    /// Put another cycle in place of one. It may have any length.
    pub fn redrawn(&self, i: usize, to: &[f32]) -> Result<Self> {
        self.there(i)?;
        ensure!(to.len() >= 2, "There is nothing drawn");
        self.change(|all| {
            all[i] = held(files::sized(to, self.size()));
            Ok(())
        })
    }
    /// Set the level and phase of some harmonics of a cycle, as `polar` gives
    /// them, and leave the others.
    pub fn barred(&self, i: usize, bars: &[(usize, f64, f64)]) -> Result<Self> {
        self.there(i)?;
        let top = self.size().div_ceil(2) - 1;
        let mut all = harmonics(&self.cycle(i));
        for &(h, level, phase) in bars {
            ensure!(
                (1..=top.min(RICH)).contains(&h) && level.is_finite() && phase.is_finite(),
                "This cycle has no such harmonic"
            );
            if all.0.len() <= h {
                all.0.resize(h + 1, 0.);
                all.1.resize(h + 1, 0.);
            }
            let (sin, cos) = (TAU * phase.rem_euclid(1.)).xsin_cos();
            let level = level.clamp(0., 1.);
            (all.0[h], all.1[h]) = (level * cos, level * sin);
        }
        self.change(|cycles| {
            cycles[i] = held(cycle(&all, self.size()));
            Ok(())
        })
    }
    /// Copies of a cycle right behind it.
    pub fn doubled(&self, i: usize, count: usize) -> Result<Self> {
        self.there(i)?;
        self.change(|all| {
            let one = all[i].clone();
            all.splice(i + 1..i + 1, vec![one; count]);
            Ok(())
        })
    }
    pub fn without(&self, i: usize) -> Result<Self> {
        self.there(i)?;
        ensure!(self.cycles() > 1, "A table has one cycle at least");
        self.change(|all| {
            all.remove(i);
            Ok(())
        })
    }
    /// Fill what lies between two cycles, whichever comes first.
    pub fn filled(&self, a: usize, b: usize, how: Fill) -> Result<Self> {
        let (a, b) = (a.min(b), a.max(b));
        self.there(b)?;
        ensure!(b > a + 1, "There is no cycle between these two");
        self.change(|all| {
            let ends = [harmonics(&all[a]), harmonics(&all[b])];
            for i in a + 1..b {
                let f = (i - a) as f64 / (b - a) as f64;
                all[i] = match how {
                    Fill::Crossfade => {
                        let both = all[a].iter().zip(&all[b]);
                        both.map(|(x, y)| x + (y - x) * f as f32).collect()
                    }
                    Fill::Spectrum => {
                        let mut out = ends[0].clone();
                        for h in 1..out.0.len() {
                            let [(l, p), (m, q)] = [0, 1].map(|k| polar(&ends[k], h));
                            // Where one of them is silent, the other leads.
                            let (p, q) = match (l > 0., m > 0.) {
                                (false, _) => (q, q),
                                (_, false) => (p, p),
                                _ => (p, q),
                            };
                            let way = (q - p + 0.5).rem_euclid(1.) - 0.5;
                            let level = l + (m - l) * f;
                            let (sin, cos) = (TAU * (p + way * f)).xsin_cos();
                            (out.0[h], out.1[h]) = (level * cos, level * sin);
                        }
                        held(cycle(&out, self.size()))
                    }
                };
            }
            Ok(())
        })
    }
    /// Every cycle at full scale. Silent ones stay as they are.
    pub fn evened(&self) -> Result<Self> {
        self.change(|all| {
            for c in all {
                let peak = c.iter().fold(0f32, |a, x| a.max(x.abs()));
                if peak > 1e-4 {
                    c.iter_mut().for_each(|x| *x /= peak);
                }
            }
            Ok(())
        })
    }
    /// Without what does not swing.
    pub fn centred(&self) -> Result<Self> {
        self.change(|all| {
            for c in all {
                let mean = c.iter().map(|x| *x as f64).sum::<f64>() / c.len() as f64;
                // Less than a step of 16 bits says nothing.
                if mean.abs() > 0.5 / 32767. {
                    c.iter_mut().for_each(|x| *x -= mean as f32);
                }
            }
            Ok(())
        })
    }
    /// Turn every cycle so that its fundamental begins at zero and rises. The
    /// shapes stay. Without a fundamental a cycle stays where it is.
    pub fn started(&self) -> Result<Self> {
        self.change(|all| {
            for c in all {
                let h = harmonics(c);
                let loud = (1..h.0.len()).map(|k| polar(&h, k).0).fold(0f64, f64::max);
                let (level, phase) = polar(&h, 1);
                if level > loud * 0.02 {
                    *c = cycle(&turned(&h, -phase), c.len());
                }
            }
            Ok(())
        })
    }
    /// Give each harmonic one phase in all cycles, so that none of them cancel
    /// in a cross-fade. The shapes change and the levels stay.
    pub fn agreed(&self) -> Result<Self> {
        self.change(|all| {
            let parts: Vec<Harmonics> = all.iter().map(|c| harmonics(c)).collect();
            if let Some(new) = dsp::aligned(&parts) {
                for (c, h) in all.iter_mut().zip(&new) {
                    *c = cycle(h, c.len());
                }
            }
            Ok(())
        })
    }
    /// Harmonics of a cycle, as the page shows them.
    pub fn parts(&self, i: usize) -> Harmonics {
        harmonics(&self.cycle(i))
    }
}
