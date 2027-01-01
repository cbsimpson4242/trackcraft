// SPDX-License-Identifier: GPL-3.0-or-later
//! Arithmetic that compilers can run on several samples at once, the shared
//! band-limited waves, and the filters around an oversampled patch.
use crate::audio::exact::Exact;
use std::f64::consts::{PI, TAU};
use std::sync::OnceLock;

/// Remove denormals from recursive state.
#[inline(always)]
pub fn flush(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.
    } else {
        x
    }
}
pub fn amp(db: f32) -> f32 {
    10f32.xpowf(db / 20.)
}
/// Repeatable random number in -1..1 that can be read in any order.
#[inline]
pub fn random(seed: u64, i: u64) -> f32 {
    let mut z = (seed << 40 ^ i).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u32 << 23) as f32 - 1.
}
/// Rounds off a step at phase 0 so it aliases far less.
pub fn blep(t: f32, step: f32) -> f32 {
    if t < step {
        let x = t / step;
        x + x - x * x - 1.
    } else if t > 1. - step {
        let x = (t - 1.) / step;
        x * x + x + x + 1.
    } else {
        0.
    }
}

/// Nearest whole number, for anything below four million.
#[inline(always)]
fn near(x: f32) -> f32 {
    const MAGIC: f32 = 12_582_912.;
    (x + MAGIC) - MAGIC
}
/// Sine of so many cycles, to about 1e-6.
#[inline(always)]
pub fn sin(t: f32) -> f32 {
    let r = t - near(t);
    let a = 0.25 - (r.abs() - 0.25).abs();
    let x = a * std::f32::consts::TAU;
    let q = x * x;
    let y = x
        * (1.
            + q * (-1. / 6.
                + q * (1. / 120.
                    + q * (-1. / 5040. + q * (1. / 362_880. - q * (1. / 39_916_800.))))));
    y.copysign(r)
}
/// 2 to the power of x, to about 1e-6 of itself.
#[inline(always)]
pub fn exp2(x: f32) -> f32 {
    // The whole part ends up in the low bits of a large enough float.
    const MAGIC: f32 = 12_582_912.;
    let big = x.clamp(-120., 120.) + MAGIC;
    let i = big.to_bits().wrapping_sub(MAGIC.to_bits());
    let f = (x.clamp(-120., 120.) - (big - MAGIC)) * std::f32::consts::LN_2;
    let y = 1.
        + f * (1. + f * (0.5 + f * (1. / 6. + f * (1. / 24. + f * (1. / 120. + f * (1. / 720.))))));
    y * f32::from_bits(i.wrapping_add(127) << 23)
}
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    exp2(x * std::f32::consts::LOG2_E)
}
#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    // Odd by construction, so silence stays silent.
    let e = exp(-2. * x.abs().min(20.));
    ((1. - e) / (1. + e)).copysign(x)
}
/// Cheaper stand-in for `tanh` with the same slope at 0 and the same limits,
/// reached at 1.5.
#[inline(always)]
pub fn soft(x: f32) -> f32 {
    let x = x.clamp(-1.5, 1.5);
    // Below this the bend is less than the last digit of `x` and changes no
    // bit of it, but the cube falls below the normal range on its way to 0.
    let bent = if x.abs() < 1e-4 { -0. } else { x };
    x - bent * bent * bent * (4. / 27.)
}
/// A damping coefficient chosen for 48 kHz, at several times that rate.
pub fn dull(k: f32, times: f64) -> f32 {
    if times == 1. {
        k
    } else {
        1. - (1. - k).xpowf(1. / times as f32)
    }
}
/// Without the function call that `f32::floor` costs on plain x86-64.
#[inline(always)]
pub fn floor(x: f32) -> f32 {
    let t = x as i32 as f32;
    if t > x {
        t - 1.
    } else {
        t
    }
}
#[inline(always)]
pub fn floor64(x: f64) -> f64 {
    let t = x as i64 as f64;
    if t > x {
        t - 1.
    } else {
        t
    }
}
/// Warped cutoff for a trapezoidal filter. `f` is hertz over the sample rate.
#[inline(always)]
pub fn warp(f: f32) -> f32 {
    let f = f.clamp(1e-5, 0.49);
    sin(f / 2.) / sin(f / 2. + 0.25)
}
/// One frame of a ladder: four one-pole stages in a loop, solved without a
/// delay in it. `a` is the gain of a stage, `k` that of the loop and `turn`
/// what the loop leaves of the input. Returns what enters the first stage and
/// what leaves each of them.
#[inline(always)]
pub fn ladder([s0, s1, s2, s3]: &mut [f32; 4], x: f32, a: f32, k: f32, turn: f32) -> [f32; 5] {
    let rest = (((a * *s0 + *s1) * a + *s2) * a + *s3) * (1. - a);
    let y0 = soft((x - k * rest) * turn);
    let v = (y0 - *s0) * a;
    let y1 = v + *s0;
    *s0 = y1 + v;
    let v = (y1 - *s1) * a;
    let y2 = v + *s1;
    *s1 = y2 + v;
    let v = (y2 - *s2) * a;
    let y3 = v + *s2;
    *s2 = y3 + v;
    let v = (y3 - *s3) * a;
    let y4 = v + *s3;
    *s3 = flush(y4 + v);
    [y0, y1, y2, y3, y4]
}
/// Low 24 dB, low 12 dB, band and high-pass from the taps of a ladder.
#[inline(always)]
pub fn ladder_out(mode: u8, [y0, y1, y2, y3, y4]: [f32; 5]) -> f32 {
    match mode {
        0 => y4,
        1 => y2,
        2 => 4. * (y2 - 2. * y3 + y4),
        _ => y0 - 4. * y1 + 6. * y2 - 4. * y3 + y4,
    }
}
/// Loop gain of a ladder at a resonance from 0 to 1. It sings just below one.
pub const LADDER_LOOP: f32 = 4.2;
/// Frames of delay that tune a comb with a one-pole filter in its loop to `f`
/// cycles per frame. The filter holds the loop up a little, too.
#[inline(always)]
pub fn comb_delay(f: f32, damp: f32) -> f32 {
    let w = std::f32::consts::TAU * f;
    let q = 1. - damp;
    let late = (q * w.xsin()).xatan2(1. - q * w.xcos()) / w;
    1. / f - late
}
/// Fraction of a phase, never quite one.
#[inline(always)]
pub fn fract(x: f32) -> f32 {
    let t = x - x as i32 as f32;
    let t = if t < 0. { t + 1. } else { t };
    if t >= 1. {
        0.
    } else {
        t
    }
}
/// Per-frame coefficient that covers all but 1/10000 of the way in this many
/// frames.
#[inline(always)]
pub fn reach(frames: f32) -> f32 {
    1. - exp(-9.21 / frames.max(1.))
}
/// Smooth curve through b and c, `t` of the way from one to the other.
#[inline(always)]
pub fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let m = (c - a) * 0.5;
    let n = (d - b) * 0.5;
    let v = b - c;
    b + t * (m + t * (-3. * v - 2. * m - n + t * (2. * v + m + n)))
}

/// The turns of a transform, for lengths up to one. Whoever makes many of them
/// keeps these, as they are most of the work.
pub struct Turns(Vec<Vec<(f64, f64)>>);
impl Turns {
    /// `sign` is 1 for the inverse, which does not scale.
    pub fn new(most: usize, sign: f64) -> Self {
        let sizes = (1..=most.ilog2()).map(|bits| 1usize << bits);
        let turns = |len: usize| {
            let all = (0..len / 2).map(|k| (sign * TAU * k as f64 / len as f64).xsin_cos());
            all.collect()
        };
        Self(sizes.map(turns).collect())
    }
    /// Radix-2 transform in place.
    pub fn run(&self, re: &mut [f64], im: &mut [f64]) {
        let n = re.len();
        assert!(n.is_power_of_two() && im.len() == n);
        let mut j = 0;
        for i in 1..n {
            let mut bit = n >> 1;
            while j & bit != 0 {
                j ^= bit;
                bit >>= 1;
            }
            j |= bit;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        for turns in &self.0[..n.ilog2() as usize] {
            let half = turns.len();
            for start in (0..n).step_by(half * 2) {
                for (k, (s, c)) in turns.iter().enumerate() {
                    let (a, b) = (start + k, start + k + half);
                    let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                    (re[b], im[b]) = (re[a] - x, im[a] - y);
                    (re[a], im[a]) = (re[a] + x, im[a] + y);
                }
            }
        }
    }
}
/// Radix-2 transform in place, `sign` 1 for the inverse without scaling.
pub fn fft(re: &mut [f64], im: &mut [f64], sign: f64) {
    Turns::new(re.len(), sign).run(re, im);
}

/// One cycle without anything above its highest harmonic. Three more points
/// let four neighbours be read without wrapping.
pub struct Wave {
    size: f32,
    data: Vec<f32>,
}
impl Wave {
    #[inline(always)]
    pub fn read(&self, t: f32) -> f32 {
        let x = t * self.size;
        let i = x as i32 as usize;
        let f = x - i as f32;
        match self.data.get(i..i + 4) {
            Some(&[a, b, c, d]) => hermite(a, b, c, d, f),
            _ => 0.,
        }
    }
}
/// The same cycle for every register. Notes below 19 kHz lose nothing that can
/// be heard, and what folds back lands above 19 kHz.
pub struct Bank {
    waves: Vec<Wave>,
    /// The wave for a highest harmonic.
    pick: Vec<u8>,
}
/// Highest harmonic over the sample rate.
const ROOM: f32 = 0.583;
impl Bank {
    /// From the strengths of sine and cosine harmonics, the first at index 1.
    pub fn new(sines: &[f64], cosines: &[f64], normal: bool) -> Self {
        let mut out = Self::sized(sines, cosines, (16, 8192));
        if normal {
            out.scale(1. / out.peak());
        }
        out
    }
    /// The loudest number of the richest wave.
    pub fn peak(&self) -> f32 {
        let loud = |w: &Wave| w.data.iter().fold(0f32, |a, x| a.max(x.abs()));
        self.waves.last().map_or(1., loud).max(1e-6)
    }
    pub fn scale(&mut self, gain: f32) {
        let all = self.waves.iter_mut().flat_map(|w| &mut w.data);
        all.for_each(|x| *x *= gain);
    }
    /// The same with so many points for one turn of the highest harmonic, and
    /// at most so many in all.
    pub fn sized(sines: &[f64], cosines: &[f64], size: (usize, usize)) -> Self {
        Self::turned(sines, cosines, size, &Turns::new(size.1.max(256), 1.))
    }
    /// The same with turns that are there already.
    fn turned(
        sines: &[f64],
        cosines: &[f64],
        (fine, longest): (usize, usize),
        turns: &Turns,
    ) -> Self {
        let most = sines.len() - 1;
        let mut tops = vec![];
        let mut top = 1.;
        while (top as usize) < most {
            tops.push(top as usize);
            top = if top < 16. {
                top + 1.
            } else {
                top * 2f64.sqrt()
            };
        }
        tops.push(most);
        let waves: Vec<Wave> = tops
            .iter()
            .map(|&top| {
                let n = (top * fine).next_power_of_two().clamp(256, longest);
                let (mut re, mut im) = (vec![0.; n], vec![0.; n]);
                for h in 1..=top {
                    // Half on each side of the spectrum.
                    (re[h], im[h]) = (cosines[h] / 2., -sines[h] / 2.);
                    (re[n - h], im[n - h]) = (cosines[h] / 2., sines[h] / 2.);
                }
                turns.run(&mut re, &mut im);
                let at = |i: usize| re[i % n] as f32;
                Wave {
                    size: n as f32,
                    data: (0..n + 3).map(|i| at(i + n - 1)).collect(),
                }
            })
            .collect();
        let pick = (0..=most)
            .map(|h| (tops.partition_point(|&t| t <= h.max(1)) - 1) as u8)
            .collect();
        Self { waves, pick }
    }
    /// The richest wave that still fits a phase step per sample.
    #[inline(always)]
    fn top(&self, step: f32) -> usize {
        let most = (ROOM / step.abs().max(1e-6)) as i32;
        self.pick[(most as usize).min(self.pick.len() - 1)] as usize
    }
    #[inline(always)]
    pub fn at(&self, step: f32) -> &Wave {
        &self.waves[self.top(step)]
    }
}

const HARMONICS: usize = 1024;
pub fn saw() -> &'static Bank {
    static BANK: OnceLock<Bank> = OnceLock::new();
    BANK.get_or_init(|| {
        let s: Vec<f64> = (0..=HARMONICS)
            .map(|h| if h == 0 { 0. } else { -2. / (PI * h as f64) })
            .collect();
        Bank::new(&s, &vec![0.; HARMONICS + 1], false)
    })
}
pub fn triangle() -> &'static Bank {
    static BANK: OnceLock<Bank> = OnceLock::new();
    BANK.get_or_init(|| {
        let s: Vec<f64> = (0..=HARMONICS)
            .map(|h| match h % 4 {
                1 => 8. / (PI * h as f64).powi(2),
                3 => -8. / (PI * h as f64).powi(2),
                _ => 0.,
            })
            .collect();
        Bank::new(&s, &vec![0.; HARMONICS + 1], false)
    })
}

/// Waves in one wavetable, and the harmonics each may have.
pub const FRAMES: usize = 16;
const RICH: usize = 256;
/// The strengths of the sine and cosine harmonics of one wave, the first at
/// index 1.
pub type Harmonics = (Vec<f64>, Vec<f64>);
/// How a place between two waves of a table sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    /// Both at once, one softer as the other gets louder.
    #[default]
    Crossfade,
    /// The nearer one alone. The way over takes a sixteenth of the distance,
    /// so that it does not click.
    Step,
    /// Every harmonic goes from its strength in one to that in the other.
    Spectral,
}
pub const BLENDS: &[&str] = &["Crossfade", "Step", "Spectral"];
impl Blend {
    #[inline(always)]
    pub fn of(setting: f32) -> Self {
        match setting as usize {
            1 => Self::Step,
            2 => Self::Spectral,
            _ => Self::Crossfade,
        }
    }
    /// How much of the second one there is so far on the way to it.
    #[inline(always)]
    pub fn share(self, f: f32) -> f32 {
        match self {
            Self::Step => ((f - 0.5) * 16. + 0.5).clamp(0., 1.),
            _ => f,
        }
    }
    /// Where to look for a mix of two neighbours instead, among so many steps
    /// from the first one to the last.
    pub fn share_among(self, steps: usize, at: f32) -> f32 {
        if self != Self::Step {
            return at;
        }
        let x = at.clamp(0., 1.) * steps as f32;
        let i = x.floor();
        (i + self.share(x - i)) / steps as f32
    }
}
pub struct Table {
    waves: Vec<Bank>,
    /// The same waves with each harmonic at one phase throughout, so that no
    /// two of them ever cancel. None if they are like that already.
    level: Option<Vec<Bank>>,
}
/// Turn each harmonic of all waves to the phase it has most of the time.
pub fn aligned(all: &[Harmonics]) -> Option<Vec<Harmonics>> {
    let mut out = all.to_vec();
    let mut turned = false;
    for h in 1..all[0].0.len() {
        let of = |w: &Harmonics| (w.0[h], w.1[h]);
        let size = |(a, b): (f64, f64)| (a * a + b * b).sqrt();
        let loud = all.iter().map(|w| size(of(w))).fold(0., f64::max);
        if loud <= 0. {
            continue;
        }
        let sum = all
            .iter()
            .map(of)
            .fold((0., 0.), |s, x| (s.0 + x.0 * size(x), s.1 + x.1 * size(x)));
        // Where they point all ways, the loudest one leads.
        let lead = if size(sum) > loud * loud * 0.1 {
            sum
        } else {
            let first = all.iter().map(of).find(|x| size(*x) == loud);
            first.unwrap_or(sum)
        };
        let (a, b) = (lead.0 / size(lead), lead.1 / size(lead));
        for (w, new) in all.iter().zip(&mut out) {
            let own = size(of(w));
            turned |= (own * a - w.0[h]).abs().max((own * b - w.1[h]).abs()) > loud * 1e-6;
            (new.0[h], new.1[h]) = (own * a, own * b);
        }
    }
    turned.then_some(out)
}
impl Table {
    /// Each wave as loud as the others, or all by one gain that brings the
    /// loudest to full scale.
    pub fn new(all: &[Harmonics], each: bool, size: (usize, usize)) -> Self {
        let turns = Turns::new(size.1.max(256), 1.);
        let make = |all: &[Harmonics]| -> Vec<Bank> {
            let banks = all.iter().map(|(s, c)| Bank::turned(s, c, size, &turns));
            banks.collect()
        };
        let mut waves = make(all);
        let mut level = aligned(all).map(|all| make(&all));
        let loudest = waves.iter().map(Bank::peak).fold(0f32, f32::max);
        for (i, w) in waves.iter_mut().enumerate() {
            let gain = 1. / if each { w.peak() } else { loudest };
            w.scale(gain);
            if let Some(level) = &mut level {
                level[i].scale(gain);
            }
        }
        Self { waves, level }
    }
    /// How many numbers it takes.
    pub fn size(&self) -> usize {
        let banks = self.waves.iter().chain(self.level.iter().flatten());
        banks.flat_map(|b| &b.waves).map(|w| w.data.len()).sum()
    }
    /// The two waves around a place, and how much of the second one is heard.
    #[inline(always)]
    pub fn pick(&self, how: Blend, at: f32, top: usize) -> (&Wave, &Wave, f32) {
        let all = match (how, &self.level) {
            (Blend::Spectral, Some(level)) => level,
            _ => &self.waves,
        };
        let last = all.len() - 1;
        let x = at.clamp(0., 1.) * last as f32;
        let i = (x as usize).min(last.saturating_sub(1));
        let next = &all[(i + 1).min(last)].waves[top];
        (&all[i].waves[top], next, how.share(x - i as f32))
    }
    /// `at` runs from 0 to 1 through the waves. `top` comes from the step.
    #[inline(always)]
    pub fn blend(&self, how: Blend, at: f32, t: f32, top: usize) -> f32 {
        let (a, b, f) = self.pick(how, at, top);
        let a = a.read(t);
        if f == 0. {
            return a;
        }
        a + (b.read(t) - a) * f
    }
    /// All waves have the same harmonics, so one choice does for all.
    #[inline(always)]
    pub fn top(&self, step: f32) -> usize {
        self.waves[0].top(step)
    }
}
/// Factory wavetable by its position in `kinds::TABLES`, made on first use.
pub fn table(i: usize) -> &'static Table {
    static ALL: [OnceLock<Table>; 8] = [const { OnceLock::new() }; 8];
    let i = i % ALL.len();
    ALL[i].get_or_init(|| {
        let all: Vec<_> = (0..FRAMES).map(|k| frame(i, k)).collect();
        Table::new(&all, true, (16, 8192))
    })
}
fn frame(table: usize, k: usize) -> Harmonics {
    let x = k as f64 / (FRAMES - 1) as f64;
    let (mut s, mut c) = (vec![0.; RICH + 1], vec![0.; RICH + 1]);
    let bump = |h: f64, at: f64, wide: f64| (-((h - at) / wide).powi(2)).xexp();
    for i in 1..=RICH {
        let h = i as f64;
        let odd = i % 2 == 1;
        // Everything fades towards the top, which keeps the waves smooth.
        let soft = 1. - (h / (RICH as f64 + 1.)).powi(4);
        let tri = match i % 4 {
            1 => 8. / (PI * h).powi(2),
            3 => -8. / (PI * h).powi(2),
            _ => 0.,
        };
        match table {
            0 => {
                let sine = f64::from(i == 1);
                let saw = 2. / (PI * h) * if odd { 1. } else { -1. };
                let square = if odd { 4. / (PI * h) } else { 0. };
                let all = [sine, tri, saw, square];
                let at = x * 3.;
                let j = (at as usize).min(2);
                s[i] = (all[j] + (all[j + 1] - all[j]) * (at - j as f64)) * soft;
            }
            1 => s[i] = (1. + 10. * bump(h, 1. + 23. * x, 1.6)) / h.xpowf(1.4) * soft,
            2 => {
                let wide = 0.5 - 0.46 * x;
                c[i] = 4. / (PI * h) * (PI * h * wide).xsin() * soft;
            }
            3 => {
                // A, E, I, O and U over a fundamental of 110 Hz.
                const VOWELS: [[f64; 3]; 5] = [
                    [650., 1080., 2650.],
                    [400., 1700., 2600.],
                    [290., 1870., 2800.],
                    [400., 800., 2600.],
                    [350., 600., 2700.],
                ];
                let at = x * 4.;
                let j = (at as usize).min(3);
                let mut a = 0.02;
                for (n, gain) in [1., 0.5, 0.35].into_iter().enumerate() {
                    let hz = VOWELS[j][n] + (VOWELS[j + 1][n] - VOWELS[j][n]) * (at - j as f64);
                    a += gain * bump(h * 110., hz, 90. + 40. * n as f64);
                }
                s[i] = a / h.sqrt() * soft;
            }
            4 => {
                let bars = [(1, 1.), (2, 0.8), (3, 0.6), (4, 0.5), (6, 0.4), (8, 0.4)];
                let more = [(5, 0.3), (10, 0.3), (12, 0.3), (16, 0.3)];
                let find = |all: &[(usize, f64)]| all.iter().find(|b| b.0 == i).map_or(0., |b| b.1);
                let rank = bars.iter().position(|b| b.0 == i).unwrap_or(0) as f64;
                let pulled = (x * 8. - rank + 1.).clamp(0., 1.);
                s[i] = find(&bars) * pulled + find(&more) * (x * 2. - 1.).max(0.);
            }
            5 => {
                const PARTIALS: [usize; 9] = [1, 3, 7, 11, 17, 23, 31, 41, 53];
                if let Some(n) = PARTIALS.iter().position(|p| *p == i) {
                    let swell = 0.5 + 0.5 * (TAU * (x * (1. + n as f64 * 0.5))).xcos();
                    s[i] = swell / (1. + n as f64 * 0.7);
                }
            }
            6 => s[i] = (PI * h * (0.02 + 0.3 * x)).xcos().abs().powi(2) / h * soft,
            _ => {
                let turn = random(7, i as u64) as f64 * TAU * x;
                let dip = 1. - 0.9 * bump((h * 0.7).xsin(), 1. - 2. * x, 0.35);
                (s[i], c[i]) = (dip * turn.xcos() / h * soft, dip * turn.xsin() / h * soft);
            }
        }
    }
    (s, c)
}

/// Coefficients of a half-band filter made of two chains of all-passes, after
/// Valenzuela and Constantinides. `edge` is the width of the transition band
/// over the higher sample rate.
fn half<const N: usize>(edge: f64) -> [f32; N] {
    let k = ((1. - edge * 2.) * PI / 4.).xtan().powi(2);
    let root = (1. - k * k).xpowf(0.25);
    let e = 0.5 * (1. - root) / (1. + root);
    let e4 = e.powi(4);
    let q = e * (1. + e4 * (2. + e4 * (15. + 150. * e4)));
    let order = (N * 2 + 1) as f64;
    let mut out = [0.; N];
    for (i, c) in out.iter_mut().enumerate() {
        let at = (i + 1) as f64 * PI / order;
        let (mut num, mut den) = (0., 0.5);
        for n in 0..20i32 {
            let sign = if n % 2 == 0 { 1. } else { -1. };
            num += sign * q.powi(n * (n + 1)) * ((2 * n + 1) as f64 * at).xsin();
            if n > 0 {
                den += sign * q.powi(n * n) * ((2 * n) as f64 * at).xcos();
            }
        }
        let w = (num * q.xpowf(0.25) / den).powi(2);
        let x = ((1. - w * k) * (1. - w / k)).sqrt() / (1. + w);
        *c = ((1. - x) / (1. + x)) as f32;
    }
    out
}
/// Doubles or halves the sample rate.
#[derive(Clone)]
pub struct Half<const N: usize> {
    coef: [f32; N],
    x: [f32; N],
    y: [f32; N],
}
impl<const N: usize> Half<N> {
    fn new(edge: f64) -> Self {
        Self {
            coef: half(edge),
            x: [0.; N],
            y: [0.; N],
        }
    }
    fn reset(&mut self) {
        (self.x, self.y) = ([0.; N], [0.; N]);
    }
    #[inline(always)]
    fn run(&mut self, mut pair: [f32; 2]) -> [f32; 2] {
        for i in 0..N {
            let x = pair[i % 2];
            let y = flush((x - self.y[i]) * self.coef[i] + self.x[i]);
            (self.x[i], self.y[i]) = (x, y);
            pair[i % 2] = y;
        }
        pair
    }
    fn up(&mut self, x: f32) -> [f32; 2] {
        self.run([x, x])
    }
    fn down(&mut self, [a, b]: [f32; 2]) -> f32 {
        let [a, b] = self.run([b, a]);
        (a + b) * 0.5
    }
}
/// Both directions for one channel, at 2 or 4 times the rate.
#[derive(Clone)]
pub struct Rates {
    near: [Half<8>; 2],
    far: [Half<4>; 2],
}
impl Rates {
    pub fn new() -> Self {
        Self {
            near: [Half::new(0.04), Half::new(0.04)],
            far: [Half::new(0.14), Half::new(0.14)],
        }
    }
    pub fn reset(&mut self) {
        self.near.iter_mut().for_each(Half::reset);
        self.far.iter_mut().for_each(Half::reset);
    }
    /// Spread one sample over the first 2 or 4 places of `out`.
    pub fn up(&mut self, x: f32, out: &mut [f32]) {
        let [a, b] = self.near[0].up(x);
        if out.len() < 4 {
            out.copy_from_slice(&[a, b]);
        } else {
            out[..2].copy_from_slice(&self.far[0].up(a));
            out[2..].copy_from_slice(&self.far[0].up(b));
        }
    }
    pub fn down(&mut self, x: &[f32]) -> f32 {
        let pair = match *x {
            [a, b, c, d] => [self.far[1].down([a, b]), self.far[1].down([c, d])],
            [a, b] => [a, b],
            _ => return 0.,
        };
        self.near[1].down(pair)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_arithmetic_is_exact_enough() {
        for i in -4000..4000 {
            let x = i as f32 * 0.00731;
            let want = (TAU * x as f64).sin();
            assert!((sin(x) as f64 - want).abs() < 4e-6, "sin {x}");
            let want = (x as f64).exp2();
            assert!((exp2(x) as f64 / want - 1.).abs() < 1e-6, "exp2 {x}");
            let want = (x as f64).tanh();
            assert!((tanh(x) as f64 - want).abs() < 1e-6, "tanh {x}");
            let t = fract(x);
            assert!((0. ..1.).contains(&t) && ((x - t) - (x - t).round()).abs() < 1e-5);
        }
        for i in 1..480 {
            let f = i as f32 / 1000.;
            let want = (PI * f as f64).tan();
            assert!((warp(f) as f64 / want - 1.).abs() < 1e-3, "tan {f}");
        }
        assert_eq!((tanh(0.), sin(0.), exp2(0.)), (0., 0., 1.));
    }
    /// Loudness of a tone after a trip up and down, and of its mirror image.
    #[test]
    fn oversampling_keeps_the_band_and_drops_the_rest() {
        for (times, limit) in [(2usize, 45), (4, 45)] {
            let level = |hz: f64, down: bool| {
                let mut r = Rates::new();
                let n = 9600;
                let mut sum = 0.;
                let mut raw = vec![0.; times];
                for i in 0..n {
                    let y = if down {
                        for (k, x) in raw.iter_mut().enumerate() {
                            let t = (i * times + k) as f64 / (48000. * times as f64);
                            *x = (TAU * hz * t).sin() as f32;
                        }
                        r.down(&raw)
                    } else {
                        r.up((TAU * hz * i as f64 / 48000.).sin() as f32, &mut raw);
                        r.down(&raw)
                    };
                    if i > n / 2 {
                        sum += (y as f64).powi(2);
                    }
                }
                10. * (sum * 4. / n as f64).log10()
            };
            for hz in [50., 1000., 10000., 19000.] {
                assert!(level(hz, false).abs() < 0.05, "{times}x {hz}");
                assert!(level(hz, true).abs() < 0.05, "{times}x {hz}");
            }
            for hz in [29000., 35000., 47000.] {
                let l = level(hz, true);
                assert!(l < -2. * limit as f64 + 5., "{times}x {hz}: {l}");
            }
        }
        // Silence after a click leaves nothing behind.
        let mut r = Rates::new();
        let mut raw = [0.; 4];
        for i in 0..48000 {
            r.up(f32::from(u8::from(i == 0)), &mut raw);
            r.down(&raw);
        }
        let all = r
            .near
            .iter()
            .flat_map(|h| h.y)
            .chain(r.far.iter().flat_map(|h| h.y));
        assert!(all.into_iter().all(|y| y == 0.));
    }
}
