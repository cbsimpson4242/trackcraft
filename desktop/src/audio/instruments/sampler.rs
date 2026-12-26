// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays samples: zones over keys and velocities that can take turns, loops
//! with a crossfade, and band-limited interpolation at any speed.
use super::{
    dsp::{hash, lerp, tables, Adsr, Env, Filter, Lfo, REACH, TICK},
    params::*,
    voices::{Layer, Mods, Rules, Sound as Voice, Start, LAYERS},
    Program, Wave,
};
use serde::{Deserialize, Serialize};

pub const MAX_ZONES: usize = 512;

/// Where and how one sample plays. Positions are frames of the sample.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    #[serde(default)]
    pub name: String,
    /// Stable automation address. Zero until something in it is automated.
    #[serde(default, skip_serializing_if = "unused")]
    pub id: u16,
    /// Position in the track's bank.
    pub sample: u16,
    pub low: u8,
    pub high: u8,
    /// Velocities it answers to.
    pub soft: u8,
    pub loud: u8,
    /// Zones with numbers from 1 take turns. Zero always plays.
    #[serde(default)]
    pub turn: u8,
    /// Key that plays it as it is.
    pub root: u8,
    #[serde(default)]
    pub cents: i16,
    pub start: u64,
    pub end: u64,
    /// Repeats between these while the key is down and while it rings.
    #[serde(default)]
    pub repeat: Option<(u64, u64)>,
    /// Frames before the end of the loop that blend into its beginning.
    #[serde(default)]
    pub fade: u64,
    /// Decibels.
    #[serde(default)]
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
    /// Plays to its end whatever the key does.
    #[serde(default)]
    pub once: bool,
}
fn unused(id: &u16) -> bool {
    *id == 0
}
impl Zone {
    pub fn new(name: String, sample: u16, frames: u64, root: u8) -> Self {
        Self {
            name,
            id: 0,
            sample,
            low: 0,
            high: 127,
            soft: 1,
            loud: 127,
            turn: 0,
            root,
            cents: 0,
            start: 0,
            end: frames,
            repeat: None,
            fade: 0,
            gain: 0.,
            pan: 0.,
            once: false,
        }
    }
    pub fn valid(&self) -> bool {
        self.name.chars().count() <= 200
            && self.low <= self.high
            && self.high < 128
            && (1..=self.loud).contains(&self.soft)
            && self.loud < 128
            && self.turn <= 16
            && self.root < 128
            && self.cents.unsigned_abs() <= 1200
            && self.start < self.end
            && self.repeat.is_none_or(|(a, b)| {
                self.start <= a
                    && a < b
                    && b <= self.end
                    && self.fade <= Self::room(self.start, a, b)
            })
            && (-60.0..=24.).contains(&self.gain)
            && (-1.0..=1.).contains(&self.pan)
    }
    /// Longest crossfade of a loop.
    pub fn room(start: u64, a: u64, b: u64) -> u64 {
        (b - a).min(a - start)
    }
    pub fn holds(&self, key: u8, velocity: u8) -> bool {
        (self.low..=self.high).contains(&key) && (self.soft..=self.loud).contains(&velocity)
    }
}

/// MIDI key of a note name such as `A3`, `f#2` or `Bb-1`, or of a number.
/// Middle C is C4.
pub fn key_of(text: &str) -> Option<u8> {
    let text = text.trim();
    if let Ok(n) = text.parse::<u8>() {
        return (n < 128).then_some(n);
    }
    let mut chars = text.chars();
    let note = "c d ef g a b".find(chars.next()?.to_ascii_lowercase())? as i32;
    let rest = chars.as_str();
    let (shift, rest) = match rest.chars().next()? {
        '#' | 's' | 'S' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let digits = rest.strip_prefix('-').unwrap_or(rest);
    if digits.len() != 1 || !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let octave: i32 = rest.parse().ok()?;
    u8::try_from((octave + 1) * 12 + note + shift)
        .ok()
        .filter(|k| *k < 128)
}

// ------------------------------------------------------------ playing back

/// A place in a sample and how it moves on.
#[derive(Clone, Copy, Default)]
pub struct Tape {
    pub at: f64,
    /// It has come around at least once.
    around: bool,
}
/// Part of a sample to play.
#[derive(Clone, Copy)]
pub struct Reel {
    pub start: u64,
    pub end: u64,
    pub repeat: Option<(u64, u64)>,
    pub fade: u64,
}
/// The kernel grows with speed up to this many frames on each side.
const WIDEST: f32 = 48.;
/// Leaves room for the slope below half the rate when reading faster.
const ROOM: f32 = 0.92;
impl Tape {
    /// One frame as it is heard, with the loop unrolled.
    fn frame(&self, x: &[f32], r: &Reel, i: i64) -> [f32; 2] {
        let get = |i: i64| {
            let k = i.max(0) as usize * 2;
            match x.get(k..k + 2) {
                Some(f) if i >= 0 => [f[0], f[1]],
                _ => [0.; 2],
            }
        };
        let Some((a, b)) = r.repeat.map(|(a, b)| (a as i64, b as i64)) else {
            let inside = (r.start as i64..r.end as i64).contains(&i);
            return if inside { get(i) } else { [0.; 2] };
        };
        if i < r.start as i64 {
            return [0.; 2];
        }
        let len = b - a;
        let i = if i >= b || (self.around && i < a) {
            a + (i - a).rem_euclid(len)
        } else {
            i
        };
        let into = i - (b - r.fade as i64);
        if into < 0 || r.fade == 0 {
            return get(i);
        }
        let t = into as f32 / r.fade as f32;
        let (p, q) = (get(i), get(i - len));
        [lerp(p[0], q[0], t), lerp(p[1], q[1], t)]
    }
    /// Add frames at `speed` times the pace of the recording.
    pub fn play(&mut self, x: &[f32], r: &Reel, speed: f64, out: &mut [[f32; 2]]) {
        let t = tables();
        let speed = speed.clamp(0., 256.);
        // Reading faster moves the top of the spectrum up. Cut it first.
        let wide = (speed as f32).max(1.);
        let half = if wide == 1. {
            REACH as i64
        } else {
            (REACH as f32 * wide / ROOM).min(WIDEST).ceil() as i64
        };
        let plain = match r.repeat {
            Some((a, b)) => (if self.around { a } else { r.start }, b - r.fade),
            None => (r.start, r.end),
        };
        for y in out {
            let base = self.at.floor();
            let place = (self.at - base) as f32;
            let i = base as i64;
            let mut sum = [0f32; 2];
            let (first, last) = (i - half + 1, i + half);
            let near = first >= plain.0 as i64 && last < plain.1 as i64;
            if wide == 1. {
                let w = t.between(place);
                let from = first.max(0) as usize * 2;
                match x.get(from..from + 4 * REACH).filter(|_| near) {
                    Some(x) => {
                        for (w, f) in w.iter().zip(x.chunks_exact(2)) {
                            sum[0] += w * f[0];
                            sum[1] += w * f[1];
                        }
                    }
                    None => {
                        for (k, w) in w.iter().enumerate() {
                            let f = self.frame(x, r, first + k as i64);
                            sum[0] += w * f[0];
                            sum[1] += w * f[1];
                        }
                    }
                }
            } else {
                // Squeezed into the widest kernel, the slope gets softer.
                let narrow = ROOM / wide;
                let full = REACH as f32 * wide / ROOM <= WIDEST;
                let mut all = 0.;
                for k in first..=last {
                    let d = (k - i) as f32 - place;
                    let w = if full {
                        t.weight(d * narrow)
                    } else {
                        let x = std::f32::consts::PI * d * narrow;
                        let s = if x.abs() < 1e-4 { 1. } else { x.sin() / x };
                        let c = (std::f32::consts::FRAC_PI_2 * d / half as f32).cos();
                        s * c.max(0.) * c.max(0.)
                    };
                    let f = if near {
                        let k = k as usize * 2;
                        x.get(k..k + 2).map_or([0.; 2], |f| [f[0], f[1]])
                    } else {
                        self.frame(x, r, k)
                    };
                    all += w;
                    sum[0] += w * f[0];
                    sum[1] += w * f[1];
                }
                let level = if all > 0.1 { 1. / all } else { 0. };
                sum = sum.map(|x| x * level);
            }
            y[0] += sum[0];
            y[1] += sum[1];
            self.advance(r, speed);
        }
    }
    pub fn advance(&mut self, r: &Reel, frames: f64) {
        self.at += frames;
        if let Some((a, b)) = r.repeat {
            if self.at >= b as f64 {
                self.at = a as f64 + (self.at - a as f64) % (b - a) as f64;
                self.around = true;
            }
        }
    }
}

// -------------------------------------------------------------- instrument

const PLAY: &[Param] = &[
    semitones("tune", "Tune", 48., 0.),
    cents("fine", "Fine"),
    percent("start", "Start offset", 0.),
    percent("start_velocity", "Soft starts late", 0.),
    decibels("level", "Output", 0.),
];
const FILTER: &[Param] = &[
    choice("mode", "Type", super::dsp::FILTERS, 1),
    hertz("cutoff", "Cutoff", 20., 20_000., 20_000.),
    percent("resonance", "Resonance", 0.),
    percent("drive", "Drive", 0.),
    percent("track", "Key track", 0.),
    octaves("envelope", "Envelope", 0.),
];
const AMP: &[Param] = &[
    time("attack", "Attack", 10_000., 0.),
    time("decay", "Decay", 20_000., 500.),
    percent("sustain", "Sustain", 100.),
    time("release", "Release", 20_000., 120.),
    percent("velocity", "Velocity", 80.),
];
pub const GROUPS: &[(&str, &str, &[Param])] = &[
    ("play", "Playback", PLAY),
    ("filter", "Filter", FILTER),
    ("filter_env", "Filter envelope", SHAPER),
    ("amp_env", "Amp envelope", AMP),
    ("lfo1", "LFO 1", LFO),
    ("lfo1_to", "LFO 1 to", &[LFO_TO[0], LFO_TO[1], LFO_TO[3]]),
    ("voice", "Voices", VOICE),
    ("touch", "Expression", &[TOUCH[0], TOUCH[1], TOUCH[2]]),
];
#[derive(Clone, Default)]
pub struct Set {
    pub zones: Vec<Zone>,
    tune: f32,
    start: f32,
    start_velocity: f32,
    level: f32,
    tone: Tone,
    shaper: (Adsr, f32),
    amp: (Adsr, f32),
    slow: super::dsp::Slow,
    to_pitch: f32,
    to_cutoff: f32,
    to_level: f32,
    pub rules: Rules,
    pressure_cutoff: f32,
    pressure_level: f32,
    timbre_cutoff: f32,
}
impl Set {
    pub fn new(zones: &[Zone]) -> Self {
        Self {
            zones: zones.to_vec(),
            ..Self::default()
        }
    }
    pub fn read(&mut self, r: &mut Reader) {
        self.tune = r.raw() + r.share();
        self.start = r.share();
        self.start_velocity = r.share();
        self.level = r.gain();
        self.tone = r.tone();
        self.shaper = r.envelope();
        self.amp = r.envelope();
        self.slow = r.slow();
        self.to_pitch = r.raw();
        self.to_cutoff = r.raw();
        self.to_level = r.share();
        self.rules = r.rules();
        self.pressure_cutoff = r.raw();
        self.pressure_level = r.share();
        self.timbre_cutoff = r.raw();
    }
    pub fn lower(&mut self, semitones: f32) {
        self.tune -= semitones;
    }
    fn speed(&self, z: &Zone, pitch: f32) -> f64 {
        let up = pitch - z.root as f32 + z.cents as f32 / 100. + self.tune;
        (up as f64 / 12.).exp2()
    }
    /// Frames a zone lasts at the lowest pitch it can be bent to.
    fn length(&self, z: &Zone, key: u8, lowest: f32) -> u64 {
        if z.repeat.is_some() {
            return u64::MAX;
        }
        let low = key as f32 + lowest.min(0.) - self.to_pitch.abs() - self.rules.bend;
        ((z.end - z.start) as f64 / self.speed(z, low)).ceil() as u64 + REACH as u64
    }
    pub fn layers(
        &self,
        waves: &[Wave],
        key: u8,
        velocity: f32,
        turn: &mut u32,
        lowest: f32,
        out: &mut [Layer; LAYERS],
    ) -> usize {
        let velocity = (velocity * 127.).round().clamp(1., 127.) as u8;
        let mine = || {
            let all = self.zones.iter().enumerate();
            all.filter(|(_, z)| z.holds(key, velocity) && (z.sample as usize) < waves.len())
        };
        let turns = mine().map(|(_, z)| z.turn as u32).max().unwrap_or(0);
        let now = if turns > 0 {
            *turn = turn.wrapping_add(1);
            (turn.wrapping_sub(1) % turns + 1) as u8
        } else {
            0
        };
        let mut n = 0;
        for (i, z) in mine().filter(|(_, z)| z.turn == 0 || z.turn == now) {
            if n == LAYERS {
                break;
            }
            out[n] = Layer {
                index: i as u16,
                choke: 0,
                // A loop would never end by itself.
                once: z.once && z.repeat.is_none(),
                most: self.length(z, key, lowest),
                ring: self.ring(),
            };
            n += 1;
        }
        n
    }
    /// Frames a note rings after its key.
    pub fn ring(&self) -> u64 {
        self.amp.0.release as u64 + 1
    }
    /// Whether some zones take turns.
    pub fn turns(&self) -> bool {
        self.zones.iter().any(|z| z.turn > 0)
    }
    pub fn tail(&self, _: &[Wave]) -> u64 {
        let once = self.zones.iter().filter(|z| z.once && z.repeat.is_none());
        let longest = once.map(|z| self.length(z, z.low, 0.)).max().unwrap_or(0);
        longest.max(self.ring())
    }
}

#[derive(Clone)]
pub struct Sound {
    zone: usize,
    tape: Tape,
    amp: Env,
    shaper: Env,
    lfo: Lfo,
    filter: Filter,
    velocity: f32,
    speed: f64,
    /// Speed and cutoff as they were looked at last.
    base: (f64, f32),
    gain: [f32; 2],
    /// Level and pan of the zone at both ends of this tick.
    side: [[f32; 2]; 2],
    frame: usize,
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, _: &Program, s: &Start) -> Self {
        let zone = s.layer as usize;
        let mut tape = Tape::default();
        let mut side = [1.; 2];
        if let Some(z) = set.zones.get(zone) {
            let late = set.start + set.start_velocity * (1. - s.velocity) * 0.25;
            let room = z.repeat.map_or(z.end, |r| r.0) - z.start;
            tape.at = z.start as f64 + (room as f64 * late.min(0.99) as f64).floor();
            side = z.side();
        }
        Self {
            zone,
            tape,
            amp: Env::default(),
            shaper: Env::default(),
            lfo: Lfo::new(&set.slow, s.time, hash(s.seed, 100)),
            filter: Filter::default(),
            velocity: s.velocity,
            speed: 1.,
            base: (1., 0.),
            gain: [0.; 2],
            side: [side; 2],
            frame: 0,
        }
    }
    fn release(&mut self, _: &Set, _: &Program) {
        self.amp.release();
        self.shaper.release();
    }
    fn skip(&mut self, set: &Set, _: &Program, frames: u64) {
        let n = frames as f32;
        self.amp.skip(&set.amp.0, n);
        self.shaper.skip(&set.shaper.0, n);
        self.lfo.next(&set.slow, n);
        if let Some(z) = set.zones.get(self.zone) {
            self.tape.advance(&z.reel(), frames as f64 * self.speed);
        }
    }
    fn look(&mut self, set: &Set, _: &Program, m: &Mods) {
        let Some(z) = set.zones.get(self.zone) else {
            return;
        };
        let mut waste = [0f32; TICK];
        let lfo = self.lfo.next(&set.slow, TICK as f32);
        let env = self.shaper.level() * lerp(1., self.velocity, set.shaper.1);
        self.shaper.fill(&set.shaper.0, &mut waste);
        let pitch = m.pitch + lfo * set.to_pitch;
        self.speed = set.speed(z, pitch);
        let octaves = env * set.tone.envelope
            + lfo * set.to_cutoff
            + m.pressure * set.pressure_cutoff
            + m.timbre * set.timbre_cutoff
            + (pitch - 60.) / 12. * set.tone.track;
        let cutoff = (set.tone.cutoff * octaves.exp2()).clamp(16., 20_000.);
        let tone = &set.tone;
        self.filter
            .tune(tone.mode, cutoff, tone.resonance, tone.drive);
        self.base = (self.speed, cutoff);
        let gain = set.level
            * lerp(1., self.velocity, set.amp.1)
            * (1. + m.pressure * set.pressure_level)
            * (1. - set.to_level * (0.5 - 0.5 * lfo));
        self.gain = [if self.frame == 0 { gain } else { self.gain[1] }, gain];
        self.side = [self.side[1], z.side()];
        self.frame = 0;
    }
    fn hurry(&mut self, set: &Set, pitch: f32, cutoff: f32) {
        self.speed = self.base.0 * (pitch as f64 / 12.).exp2();
        let tone = &set.tone;
        self.filter
            .hurry(tone.mode, self.base.1, cutoff, tone.resonance, tone.drive);
    }
    fn render(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]]) {
        let z = set.zones.get(self.zone);
        let Some((z, wave)) = z.and_then(|z| Some((z, p.waves.get(z.sample as usize)?))) else {
            return;
        };
        self.tape.play(wave, &z.reel(), self.speed, out);
        self.filter.run(out);
        let mut env = [0f32; TICK];
        self.amp.fill(&set.amp.0, &mut env[..out.len()]);
        let [a, b] = self.gain;
        for (i, (y, e)) in out.iter_mut().zip(env).enumerate() {
            let gain = e * lerp(a, b, (self.frame + i) as f32 / TICK as f32);
            let t = (self.frame + i) as f32 / TICK as f32;
            let side = [0, 1].map(|c| lerp(self.side[0][c], self.side[1][c], t));
            *y = [y[0] * gain * side[0], y[1] * gain * side[1]];
        }
        self.frame += out.len();
    }
}
impl Zone {
    /// Factors for the left and right channel.
    fn side(&self) -> [f32; 2] {
        let gain = 10f32.powf(self.gain / 20.);
        [
            gain * (1. - self.pan.max(0.)),
            gain * (1. + self.pan.min(0.)),
        ]
    }
    pub fn reel(&self) -> Reel {
        Reel {
            start: self.start,
            end: self.end,
            repeat: self.repeat,
            fade: self.fade,
        }
    }
}
