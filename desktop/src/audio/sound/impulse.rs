// SPDX-License-Identifier: GPL-3.0-or-later
//! Convolution reverb. Impulses are worked out from a few numbers here or
//! come from a file of the user's, which is then stored with the sound.
use super::{
    conv::{Convolver, Kernel},
    kit::{bessel, choice, on, Cell, Dice, Tape},
    *,
};
use crate::audio::exact;
use serde::{de::Error, Deserializer, Serializer};
use std::sync::{Mutex, Weak};

#[path = "impulse/spaces.rs"]
mod spaces;
#[path = "impulse/suit.rs"]
mod suit;
pub use spaces::SPACES;

/// All impulses are made and kept at the rate of files, and only the finished
/// one is converted for the engine.
const RATE: f32 = Rate::FILE.f32();
pub(super) const OWN: f32 = RATE;
/// Longest impulse taken from a file, in frames, and after stretching.
pub const LONGEST: usize = RATE as usize * 10;
const STRETCHED: usize = RATE as usize * 20;
/// Built-in impulses, all made by `generate`. The last is the user's own.
pub const IMPULSES: &[&str] = &[
    "Ambience",
    "Room",
    "Chamber",
    "Hall",
    "Cathedral",
    "Plate",
    "Spring",
    "Bloom",
    "File",
];
pub const FILE: usize = IMPULSES.len() - 1;
/// Which ways lead from an input side to an output side: those that the impulse
/// has, only the two that stay on their side, or all four.
const PATHS: &[&str] = &["Auto", "Two", "Four"];
/// The first of the settings that came later.
const LATER: usize = 12;
pub(super) const FADE: usize = 6;
pub(super) const BEND: usize = LATER + 3;
/// More spaces, one of which takes the place of the impulse.
pub const SPACE: usize = LATER + 5;
/// Whether the reverb takes the place of a part of the sound, or is added to
/// all of it. Then Mix says how much goes into it, as the send to a bus does.
const DRY: &[&str] = &["Blended", "Kept"];
pub const KEEP: usize = LATER + 6;

pub(super) const SPECS: &[Spec] = &[
    lin("Mix", 0., 1., 0.3, Percent),
    pick("Impulse", IMPULSES, 3).fixed(),
    lin("Start", 0., 0.95, 0., Percent).fixed(),
    lin("End", 0.05, 1., 1., Percent).fixed(),
    log("Stretch", 0.25, 4., 1., Percent).fixed(),
    lin("Reverse", 0., 1., 0., Switch).fixed(),
    lin("Fade", 0., 1., 0., Percent).fixed(),
    lin("Pre-delay", 0., 500., 0., Ms),
    lin("Width", 0., 1.5, 1., Percent),
    log("Low cut", 20., 2000., 20., Hz),
    log("High cut", 1000., 20000., 20000., Hz),
    lin("Gain", -24., 24., 0., Db),
    pick("Paths", PATHS, 0).fixed().later(),
    lin("Tune", -24., 24., 0., Semitones).fixed().later(),
    lin("Fade in", 0., 1., 0., Percent).fixed().later(),
    lin("Fade bend", -1., 1., 0., Percent).fixed().later(),
    lin("Fade out", 0., 1., 0., Percent).fixed().later(),
    pick("Space", SPACES, 0).fixed().later(),
    pick("Dry sound", DRY, 0).later(),
];

/// A recording of a space: interleaved stereo at the rate of files.
#[derive(Clone)]
pub struct Impulse {
    pub name: String,
    pcm: Arc<[f32]>,
    /// The ways that change sides, if it was recorded with them: what the left
    /// output gets from the right input, then the right one from the left.
    cross: Option<Arc<[f32]>>,
}
impl std::fmt::Debug for Impulse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Impulse {:?}, {} frames", self.name, self.frames())
    }
}
impl PartialEq for Impulse {
    fn eq(&self, other: &Self) -> bool {
        let same = |a: &Arc<[f32]>, b: &Arc<[f32]>| Arc::ptr_eq(a, b) || a[..] == b[..];
        self.name == other.name
            && same(&self.pcm, &other.pcm)
            && match (&self.cross, &other.cross) {
                (Some(a), Some(b)) => same(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
/// Frames that share one scale in a stored impulse. Sixteen bits then serve
/// the end of a tail as well as its beginning.
const GROUP: usize = 512;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    name: String,
    frames: usize,
    /// Base64: for each group its scale, then its samples in 16 bits.
    pcm: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cross: Option<String>,
}
fn pack(pcm: &[f32]) -> String {
    let mut bytes = Vec::with_capacity(pcm.len() * 2 + pcm.len() / GROUP * 2 + 8);
    for group in pcm.chunks(GROUP * 2) {
        let top = group.iter().fold(0f32, |a, x| a.max(x.abs()));
        bytes.extend(top.to_le_bytes());
        for x in group {
            let v = if top > 0. { x / top * 32767. } else { 0. };
            bytes.extend((v.round() as i16).to_le_bytes());
        }
    }
    encode(&bytes)
}
fn unpack(text: &str, frames: usize) -> Option<Arc<[f32]>> {
    let bytes = decode(text)?;
    let mut pcm = Vec::with_capacity(frames * 2);
    let mut rest = &bytes[..];
    while pcm.len() < frames * 2 {
        let n = (frames * 2 - pcm.len()).min(GROUP * 2);
        let (head, tail) = rest.split_at_checked(4 + n * 2)?;
        let top = f32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        if !(0. ..=RAIL).contains(&top) {
            return None;
        }
        let samples = head[4..].chunks_exact(2);
        pcm.extend(samples.map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32767. * top));
        rest = tail;
    }
    rest.is_empty().then(|| pcm.into())
}
impl Serialize for Impulse {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        Stored {
            name: self.name.clone(),
            frames: self.frames(),
            pcm: pack(&self.pcm),
            cross: self.cross.as_deref().map(pack),
        }
        .serialize(s)
    }
}
impl<'de> Deserialize<'de> for Impulse {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let stored = Stored::deserialize(d)?;
        let bad = || D::Error::custom("Damaged impulse");
        if !(1..=LONGEST).contains(&stored.frames) || stored.name.chars().count() > 80 {
            return Err(bad());
        }
        let read = |text: &String| unpack(text, stored.frames).ok_or_else(bad);
        Ok(Self {
            pcm: read(&stored.pcm)?,
            cross: stored.cross.as_ref().map(read).transpose()?,
            name: stored.name,
        })
    }
}
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let n = part
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= part.len() {
                DIGITS[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}
fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=').as_bytes();
    let mut values = [255u8; 256];
    for (i, d) in DIGITS.iter().enumerate() {
        values[*d as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for part in text.chunks(4) {
        let mut n = 0u32;
        for (i, c) in part.iter().enumerate() {
            let v = values[*c as usize];
            if v == 255 {
                return None;
            }
            n |= (v as u32) << (18 - 6 * i);
        }
        if part.len() == 1 {
            return None;
        }
        out.extend(&n.to_be_bytes()[1..part.len()]);
    }
    Some(out)
}

impl Impulse {
    /// From interleaved stereo at 48 kHz. Silence before the first sound and
    /// anything past the longest length is cut off.
    pub fn new(name: &str, pcm: &[f32]) -> Result<Self> {
        Self::cut(name, pcm, 2)
    }
    /// The same with all four ways: from left to left, left to right, right to
    /// left and right to right.
    pub fn wide(name: &str, pcm: &[f32]) -> Result<Self> {
        Self::cut(name, pcm, 4)
    }
    fn cut(name: &str, pcm: &[f32], wide: usize) -> Result<Self> {
        let top = pcm.iter().fold(0f32, |a, x| a.max(x.abs()));
        ensure!(
            top.is_finite() && top > 1e-6,
            "This file holds no impulse to use"
        );
        let first = pcm.iter().position(|x| x.abs() > top * 1e-3).unwrap_or(0) / wide;
        let end = (pcm.len() / wide).min(first + LONGEST);
        // Kept near full scale, so the stored form loses nothing.
        let frames = pcm[first * wide..end * wide].chunks_exact(wide);
        let pair = |a: usize, b: usize| -> Arc<[f32]> {
            frames
                .clone()
                .flat_map(|f| [f[a] / top, f[b] / top])
                .collect()
        };
        Ok(Self {
            name: name.chars().take(80).collect(),
            pcm: pair(0, wide - 1),
            cross: (wide == 4).then(|| pair(2, 1)),
        })
    }
    pub fn frames(&self) -> usize {
        self.pcm.len() / 2
    }
    #[cfg(test)]
    pub fn pcm(&self) -> &[f32] {
        &self.pcm
    }
    /// Whether it says what each side gives to the other.
    pub fn four(&self) -> bool {
        self.cross.is_some()
    }
}

/// The impulse a module uses, trimmed, turned round, stretched and faded.
pub fn shape(m: &Module) -> Vec<f32> {
    shapes(m).0
}
/// The same with the ways that change sides, if they are in use.
pub fn shapes(m: &Module) -> (Vec<f32>, Option<Vec<f32>>) {
    if choice(m.params[SPACE]) == spaces::FIRST {
        return first(m, Rate::FILE);
    }
    let which = choice(m.params[1]);
    let paths = choice(m.params[LATER]);
    let space = choice(m.params[SPACE]);
    let (mut own, mut cross) = match &m.impulse {
        _ if space > 0 => {
            let make = |pair| form(&air(spaces::make(space - 1, pair)), m);
            (make(0), (paths == 2).then(|| make(1)))
        }
        Some(i) if which == FILE => {
            let cross = match (&i.cross, paths) {
                (Some(x), 0 | 2) => Some(form(x, m)),
                // What came from one place in the middle comes from both sides.
                (None, 2) => Some(form(&i.pcm, m)),
                _ => None,
            };
            (form(&i.pcm, m), cross)
        }
        _ if which >= FILE => return (vec![], None),
        _ => {
            let make = |pair| form(&air(generate(which, pair)), m);
            (make(0), (paths == 2).then(|| make(1)))
        }
    };
    // Noise comes out as loud as it went in.
    let sum = |h: &[f32]| h.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
    let power = (sum(&own) + cross.as_deref().map_or(0., sum)) / 2.;
    let gain = (1. / power.max(1e-12).sqrt()) as f32;
    let all = own.iter_mut().chain(cross.iter_mut().flatten());
    all.for_each(|x| *x *= gain);
    (own, cross)
}
/// Whether this is the room that every track of older projects could send to.
pub fn is_first(m: &Module) -> bool {
    m.kind == Kind::Convolver && choice(m.params[SPACE]) == spaces::FIRST
}
/// The room of older projects, which keeps its own level.
fn first(m: &Module, rate: Rate) -> (Vec<f32>, Option<Vec<f32>>) {
    let make = |pair| form(&spaces::first(rate, pair), m);
    (make(0), (choice(m.params[LATER]) == 2).then(|| make(1)))
}
fn form(source: &[f32], m: &Module) -> Vec<f32> {
    let p = &m.params;
    let frames = source.len() / 2;
    let from = (p[2] as f64 * frames as f64) as usize;
    let to = ((p[3] as f64 * frames as f64) as usize).clamp(from + 1, frames.max(from + 1));
    let mut cut = source[from.min(frames) * 2..to.min(frames) * 2].to_vec();
    let n = cut.len() / 2;
    // Cut edges get a short fade, so trimming never clicks.
    let edge = (n / 2).min(96);
    for i in 0..edge {
        let g = i as f32 / edge as f32;
        for ch in 0..2 {
            if from > 0 {
                cut[i * 2 + ch] *= g;
            }
            if to < frames {
                cut[(n - 1 - i) * 2 + ch] *= g;
            }
        }
    }
    // Tuning is the same as another speed of a tape.
    let speed = (p[LATER + 1] as f64 / 12.).xexp2();
    let mut out = if p[4] == 1. && speed == 1. {
        cut
    } else {
        stretch(&cut, p[4] as f64 / speed)
    };
    let n = out.len() / 2;
    if p[6] > 0. {
        // From untouched to sixty decibels down at the end, evenly or most of
        // it late or early.
        let bend = (2. * p[BEND]).xexp2();
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            let g = if p[BEND] == 0. {
                amp(-60. * p[6] * i as f32 / n as f32)
            } else {
                amp(-60. * p[6] * (i as f32 / n as f32).xpowf(bend))
            };
            f[0] *= g;
            f[1] *= g;
        }
    }
    if on(p[5]) {
        for i in 0..n / 2 {
            out.swap(i * 2, (n - 1 - i) * 2);
            out.swap(i * 2 + 1, (n - 1 - i) * 2 + 1);
        }
    }
    // Both edges as they are heard in the end.
    for (share, late) in [(p[LATER + 2], false), (p[LATER + 4], true)] {
        let edge = (share * n as f32) as usize;
        for i in 0..edge {
            let g = 0.5 - 0.5 * (std::f32::consts::PI * (i as f32 + 0.5) / edge as f32).xcos();
            let at = if late { n - 1 - i } else { i };
            out[at * 2] *= g;
            out[at * 2 + 1] *= g;
        }
    }
    out
}
/// Longer and lower or shorter and higher, like tape, without aliases.
fn stretch(x: &[f32], ratio: f64) -> Vec<f32> {
    const REACH: f64 = 12.;
    let frames = x.len() / 2;
    let n = ((frames as f64 * ratio) as usize).clamp(1, STRETCHED);
    let cut = ratio.min(1.);
    let reach = REACH / cut;
    // One side of the windowed sinc, in fine steps.
    let table: Vec<f64> = (0..=REACH as usize * 256 + 1)
        .map(|i| {
            let t = i as f64 / 256.;
            let a = std::f64::consts::PI * t;
            let s = if t == 0. { 1. } else { a.xsin() / a };
            s * bessel(8. * (1. - (t / REACH).powi(2)).max(0.).sqrt()) / bessel(8.)
        })
        .collect();
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let at = i as f64 / ratio;
        let from = (at - reach).ceil().max(0.) as usize;
        let to = ((at + reach).floor() as usize).min(frames - 1);
        let mut sum = [0f64; 2];
        for k in from..=to {
            let t = (at - k as f64).abs() * cut * 256.;
            let j = t as usize;
            if j + 1 < table.len() {
                let h = table[j] + (table[j + 1] - table[j]) * (t - j as f64);
                sum[0] += h * x[k * 2] as f64;
                sum[1] += h * x[k * 2 + 1] as f64;
            }
        }
        out.extend(sum.map(|v| (v * cut) as f32));
    }
    out
}

/// No space holds a constant pressure, so take out what noise has of it.
fn air(mut h: Vec<f32>) -> Vec<f32> {
    let mut cells = [Cell::default(); 2];
    cells
        .iter_mut()
        .for_each(|c| c.plain(Rate::FILE, true, 30., std::f64::consts::FRAC_1_SQRT_2));
    for f in h.chunks_exact_mut(2) {
        for (ch, x) in f.iter_mut().enumerate() {
            *x = cells.iter_mut().fold(*x as f64, |x, c| c.run(ch, x)) as f32;
        }
    }
    h
}
/// Built-in impulses: noise that decays faster the higher it is, behind a
/// pattern of reflections, or an impulse sent through many allpasses. The second
/// `pair` is another place in the same space.
fn generate(which: usize, pair: usize) -> Vec<f32> {
    struct Room {
        /// Decay to -60 dB in the middle and in the treble, build-up of the
        /// tail and first reflections, all in seconds, and how many of those.
        decay: f64,
        treble: f64,
        rise: f64,
        span: f64,
        early: usize,
        bright: f64,
    }
    let room = |decay, treble, rise, span, early, bright| Room {
        decay,
        treble,
        rise,
        span,
        early,
        bright,
    };
    let r = match which {
        0 => room(0.3, 0.15, 0.002, 0.03, 14, 9000.),
        1 => room(0.6, 0.3, 0.006, 0.05, 12, 7000.),
        2 => room(1.2, 0.8, 0.01, 0.06, 16, 9000.),
        3 => room(2.6, 1.1, 0.025, 0.11, 14, 7000.),
        4 => room(6., 1.8, 0.08, 0.18, 12, 5000.),
        5 => return plate(pair),
        6 => return spring(pair),
        _ => room(2.2, 1.2, 0.9, 0., 0, 8000.),
    };
    let n = (r.decay * 1.15 * RATE as f64) as usize;
    let mut out = vec![0f32; n * 2];
    for ch in 0..2 {
        let mut dice = Dice::new(715 + which as u32 * 31 + (pair * 2 + ch) as u32 * 7919);
        let mut low = [0f64; 2];
        let two = exact::Base::new(2.);
        for i in 0..n {
            let t = i as f64 / RATE as f64;
            // The cutoff falls so that the treble is gone in its own time.
            let octaves = t * (1. / r.treble - 1. / r.decay) * 3.;
            let hz = (r.bright / two.to(octaves)).max(250.);
            let a = 1. - (-std::f64::consts::TAU * hz / RATE as f64).xexp();
            low[0] += (dice.roll() as f64 - low[0]) * a;
            low[1] += (low[0] - low[1]) * a;
            let rise = 1. - (-t / r.rise).xexp();
            let level = (-6.907_755 * t / r.decay).xexp() * rise;
            // Filtered noise is quieter, so make up for what was taken.
            out[i * 2 + ch] = (low[1] * level / a.sqrt()) as f32;
        }
        for k in 0..r.early {
            let share = (k as f64 + 0.5 + 0.4 * dice.roll() as f64) / r.early as f64;
            let at = (share * share.sqrt() * r.span * RATE as f64) as usize;
            let level = 1.6 * (-2.5 * share).xexp() * dice.roll().signum() as f64;
            // Walls take treble, so later reflections are duller.
            for (j, h) in [0.2, 0.6, 0.2].into_iter().enumerate() {
                let h = if share < 0.25 { [0., 1., 0.][j] } else { h };
                out[(at + j).min(n - 1) * 2 + ch] += (level * h) as f32;
            }
        }
    }
    taper(&mut out);
    out
}
fn taper(out: &mut [f32]) {
    let n = out.len() / 2;
    let edge = n / 10;
    for i in 0..edge {
        let g = (i as f32 / edge as f32).powi(2);
        out[(n - 1 - i) * 2] *= g;
        out[(n - 1 - i) * 2 + 1] *= g;
    }
}
/// Highs run ahead of lows in a steel sheet: dense at once, bright, with a
/// slight downward sweep.
fn plate(pair: usize) -> Vec<f32> {
    let n = RATE as usize * 2;
    let mut out = vec![0f32; n * 2];
    for ch in 0..2 {
        let mut dice = Dice::new(4242 + (pair * 2 + ch) as u32 * 977);
        let mut x = vec![0f32; n];
        for i in 0..n {
            let t = i as f32 / RATE;
            x[i] = dice.roll() * (-6.9 * t / 1.9).xexp() * (1. - (-t / 0.0015).xexp());
        }
        sweep(&mut x, 0.62, 90);
        let mut high = 0f32;
        for i in 0..n {
            // A little less bass than treble.
            high += (x[i] - high) * 0.012;
            out[i * 2 + ch] = x[i] - high * 0.8;
        }
    }
    taper(&mut out);
    out
}
/// A chain of first order allpasses delays low frequencies more.
fn sweep(x: &mut [f32], a: f32, count: usize) {
    for _ in 0..count {
        let mut z = 0f32;
        for v in x.iter_mut() {
            let y = -a * *v + z;
            z = *v + a * y;
            *v = y;
        }
    }
}
/// Echoes along a coil, each more smeared than the last.
fn spring(pair: usize) -> Vec<f32> {
    let n = RATE as usize * 5 / 2;
    let mut out = vec![0f32; n * 2];
    for ch in 0..2 {
        for (k, (seconds, level)) in [(0.0331, 1.), (0.0413, 0.8), (0.0477, 0.6)]
            .into_iter()
            .enumerate()
        {
            let step = ((seconds + (pair * 2 + ch) as f64 * 0.0013) * RATE as f64) as usize;
            let mut x = vec![0f32; n];
            // Another place along the coil hears them at other times.
            let mut at = pair * step / 3;
            let mut sign = 1.;
            while at < n {
                let t = at as f32 / RATE;
                x[at] = level as f32 * sign * (-6.9 * t / 2.2).xexp();
                sign = -sign;
                at += step;
            }
            sweep(&mut x, 0.7, 60);
            let mut low = [0f32; 2];
            for i in 0..n {
                low[0] += (x[i] - low[0]) * 0.42;
                low[1] += (low[0] - low[1]) * 0.42;
                let pan = if (k + ch) % 2 == 0 { 1. } else { 0.7 };
                out[i * 2 + ch] += low[1] * pan;
            }
        }
        // Later echoes have been along the coil more often.
        let mut side: Vec<f32> = out.iter().skip(ch).step_by(2).copied().collect();
        let copy = side.clone();
        sweep(&mut side, 0.55, 220);
        for i in 0..n {
            let t = (i as f32 / RATE / 0.5).min(1.);
            out[i * 2 + ch] = copy[i] * (1. - t) + side[i] * t;
        }
    }
    taper(&mut out);
    out
}

/// What stays on its side and, if in use, what changes sides.
struct Kernels {
    own: Arc<Kernel>,
    cross: Option<Arc<Kernel>>,
}
/// Kernels in use, so an edit elsewhere never works one out again.
type Known = ((Vec<u32>, Rate), Option<Arc<[f32]>>, Weak<Kernels>);
static KNOWN: Mutex<Vec<Known>> = Mutex::new(vec![]);
/// Called while a sound is prepared, never from the audio thread.
fn kernel(m: &Module, rate: Rate) -> Arc<Kernels> {
    let used = m.params[1..7].iter().chain(&m.params[LATER..]);
    let key = (used.map(|v| v.to_bits()).collect(), rate);
    let own = choice(m.params[1]) == FILE && choice(m.params[SPACE]) == 0;
    let file = m.impulse.as_ref().filter(|_| own);
    let file = file.map(|i| i.pcm.clone());
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.retain(|k| k.2.strong_count() > 0);
    let same = |k: &&Known| {
        k.0 == key
            && match (&k.1, &file) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    };
    if let Some(found) = known.iter().find(same).and_then(|k| k.2.upgrade()) {
        return found;
    }
    let (own, cross) = match choice(m.params[SPACE]) == spaces::FIRST {
        true => first(m, rate),
        false => {
            let (own, cross) = shapes(m);
            let cross = cross.map(|h| suit::suited(h, rate));
            (suit::suited(own, rate), cross)
        }
    };
    let made = Arc::new(Kernels {
        own: Arc::new(Kernel::new(&own, rate)),
        cross: cross.map(|h| Arc::new(Kernel::new(&h, rate))),
    });
    known.push((key, file, Arc::downgrade(&made)));
    made
}

pub(super) struct Hall {
    /// Keeps the kernels known while they are in use.
    _kernels: Arc<Kernels>,
    convolver: Box<Convolver>,
    /// Fed with the sides exchanged.
    cross: Option<Box<Convolver>>,
    pre: Tape,
    delay: f32,
    cuts: [Cell; 2],
    last: [f32; 2],
    fresh: bool,
}
impl Hall {
    pub fn new(m: &Module, rate: Rate) -> Self {
        let kernels = kernel(m, rate);
        let make = |k: &Arc<Kernel>| Box::new(Convolver::new(k.clone()));
        Self {
            convolver: make(&kernels.own),
            cross: kernels.cross.as_ref().map(make),
            _kernels: kernels,
            pre: Tape::new(rate.usize() / 2 + 64),
            delay: 0.,
            cuts: Default::default(),
            last: [0.; 2],
            fresh: true,
        }
    }
}
impl Device for Hall {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if self.last != [p[9], p[10]] {
            self.last = [p[9], p[10]];
            let q = std::f64::consts::FRAC_1_SQRT_2;
            self.cuts[0].plain(t.rate, true, p[9] as f64, q);
            self.cuts[1].cut(t.rate, false, p[10] as f64, q);
        }
        if self.fresh {
            self.delay = p[7];
            self.fresh = false;
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let own = p.rate.f32();
        let slow = pole(p.rate, 80.);
        let (low, high) = (p.to[9] > 20.5, p.to[10] < 19_990.);
        let keeps = on(p.to[KEEP]);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            self.delay = flush(self.delay + (p.to[7] - self.delay) * slow);
            let mut x = [f[0], f[1]];
            if keeps {
                x = x.map(|x| x * p.get(0, i));
            }
            for ch in 0..2 {
                let mut v = x[ch] as f64;
                if low {
                    v = self.cuts[0].run(ch, v);
                }
                if high {
                    v = self.cuts[1].run(ch, v);
                }
                x[ch] = v as f32;
            }
            let d = self.delay * own / 1000.;
            let fed = if d < 3. {
                x
            } else {
                [0, 1].map(|ch| self.pre.read(d, ch))
            };
            self.pre.write(x);
            let mut y = self.convolver.run(fed);
            if let Some(cross) = &mut self.cross {
                let z = cross.run([fed[1], fed[0]]);
                y = [y[0] + z[0], y[1] + z[1]];
            }
            let gain = p.amp(11, i);
            let side = (y[0] - y[1]) * 0.5 * p.get(8, i);
            let middle = (y[0] + y[1]) * 0.5;
            f[0] = (middle + side) * gain;
            f[1] = (middle - side) * gain;
        }
        self.cuts.iter_mut().for_each(Cell::rest);
    }
}
