// SPDX-License-Identifier: GPL-3.0-or-later
//! Drum machine: eight banks of sixteen pads, one for every note. Each plays a sample or one of
//! the drum synths here, a sound of the older fixed kit, or one of the drum
//! voices in `percussion.rs`.
use super::{
    dsp::{
        hash, lerp, level, read, soften, step, tables, Decay, Filter, Noise, REACH, SIZE, TICK,
    },
    params::*,
    percussion::{self, Hit, Strike},
    sampler::{pace, Reel, Tape, Zone},
    motion::{Lease, Pool},
    single::{punch, stress},
    stretched,
    voices::{Layer, Mods, Sound as Voice, Start, LAYERS},
    Group, Layout, Pad, Program, Wave,
};
use crate::session::{
    rate::Rate,
    stretch::{voice::Kit, Style},
};
use crate::audio::exact::Exact;
use crate::{
    audio::modulation::rush::{runs, Rushes},
    session::sequence::{decay as classic_decay, drum as classic},
};
use std::{array::from_fn, borrow::Cow, sync::Arc};

/// One for every note. The keys above the first one come first, and those below
/// it after them.
pub const PADS: usize = 128;
/// Kits had this many first. What lies behind takes room only as far as some
/// pad there holds something.
pub const KNOWN: usize = 64;
/// What a pad can play. Projects keep the position in this list.
pub const ENGINES: &[&str] = &[
    "Empty", "Sample", "Kick", "Snare", "Hat", "Clap", "Tom", "Cowbell", "Cymbal", "Perc",
    "Classic",
];
pub const SAMPLE: usize = 1;
const CLASSIC: usize = 10;
/// What the four knobs do for each of them.
pub const KNOBS: [[&str; 4]; 11] = [
    ["-", "-", "-", "-"],
    ["Tone", "Drive", "-", "-"],
    ["Sweep", "Sweep time", "Click", "Drive"],
    [crate::lang::twice::DRUM_SNAP, "Snap tone", "Body length", "Drive"],
    ["Metal", "Tone", "Tick", "Spread"],
    ["Bursts", "Tone", "Room", "Width"],
    ["Sweep", "Sweep time", "Skin", "Drive"],
    ["Interval", "Tone", "Strike", "Drive"],
    ["Metal", "Tone", "Shimmer", "Spread"],
    ["Partial", "Wood", "Noise", "Drive"],
    ["-", "-", "-", "-"],
];
/// A sample pad with its decay at the end of the range plays all of it.
const WHOLE: f32 = 10_000.;

const PAD: &[Param] = &[
    choice("engine", "Sound", ENGINES, 0),
    semitones("tune", "Tune", 36., 0.),
    time("decay", "Decay", WHOLE, 400.),
    percent("a", "A", 50.),
    percent("b", "B", 50.),
    percent("c", "C", 50.),
    percent("d", "D", 0.),
    decibels("gain", "Gain", 0.),
    amount("pan", "Pan", 0.),
    Param {
        id: "choke",
        name: "Choke group",
        min: 0.,
        max: 16.,
        default: 0.,
        unit: Unit::Level,
    },
    percent("velocity", "Velocity", 80.),
    percent("start", "Start", 0.),
    key("key", "Classic key", 127., 36.),
    // These came later. Files that number the settings have them at the end.
    choice("model", "Drum voice", percussion::FIRST_NAMES, 0),
    percent("e", "E", 50.),
    percent("f", "F", 0.),
    percent("accent", "Accent", 0.),
    choice("mute", "Mute", &["Off", "On"], 0),
    choice("solo", "Solo", &["Off", "On"], 0),
    choice("later", "Further voice", percussion::LATER, 0),
    choice("latest", "Latest voice", percussion::LATEST, 0),
];
/// Settings that pads had first.
pub const FIRST: usize = 13;
/// Settings of one pad.
pub const PAD_SIZE: usize = PAD.len();
/// Where some of them are.
pub const CHOKING: usize = 9;
pub const MODEL: usize = 13;
pub const ACCENT: usize = 16;
pub const MUTE: usize = 17;
pub const SOLO: usize = 18;
pub const LATER: usize = 19;
pub const LATEST: usize = 20;
const KIT: &[Param] = &[
    key("base", "First key", 64., 36.),
    choice("soft", "Soft clip", &["Off", "On"], 0),
    decibels("level", "Output", 0.),
];
/// Parameters of one pad, for pages that show one at a time.
pub fn place(pad: usize, i: usize) -> usize {
    let before = if pad < KNOWN { 0 } else { STACK.len() };
    KIT.len() + pad * PAD.len() + before + i
}
/// Where the settings of every instrument stand: behind the pads that were here
/// first.
pub const STACKED: usize = KIT.len() + KNOWN * PAD_SIZE;
/// How many settings there are up to the end of so many pads.
pub fn size(pads: usize) -> usize {
    place(pads.clamp(KNOWN, PADS), 0)
}
/// The pads that so many settings are for.
fn pads_in(size: usize) -> usize {
    size.saturating_sub(KIT.len() + STACK.len()) / PAD.len()
}
/// The pad a parameter belongs to, and its position among those of a pad.
pub fn spot(i: usize) -> Option<(usize, usize)> {
    let i = match i {
        STACKED.. => i.checked_sub(STACKED + STACK.len())? + KNOWN * PAD.len(),
        _ => i.checked_sub(KIT.len())?,
    };
    Some((i / PAD.len(), i % PAD.len()))
}
/// Which of the knobs a parameter of a pad is. The last two came later.
pub fn knob_at(k: usize) -> Option<usize> {
    match k {
        3..=6 => Some(k - 3),
        14 | 15 => Some(k - 10),
        _ => None,
    }
}
pub fn layout() -> Layout {
    let mut groups = vec![Group {
        prefix: Cow::Borrowed("kit"),
        title: Cow::Borrowed("Kit"),
        params: KIT,
    }];
    let pad = |i| Group {
        prefix: Cow::Owned(format!("pad{i:02}")),
        title: Cow::Owned(format!("Pad {i}")),
        params: PAD,
    };
    groups.extend((1..=KNOWN).map(pad));
    groups.push(Layout::stack());
    groups.extend((KNOWN + 1..=PADS).map(pad));
    Layout::of(groups)
}

/// The pad that a key plays in a kit that begins at `base`.
pub fn pad_of(base: u8, key: u8) -> usize {
    (usize::from(key) + PADS - usize::from(base)) % PADS
}
/// The key that plays a pad.
pub fn key_of(base: u8, pad: usize) -> u8 {
    ((usize::from(base) + pad) % PADS) as u8
}

#[derive(Clone, Copy, Default)]
struct Settings {
    engine: usize,
    tune: f32,
    decay: f32,
    knobs: [f32; 4],
    gain: [f32; 2],
    choke: u8,
    velocity: f32,
    start: f32,
    key: u8,
    /// Plays instead of the engine, if there is one.
    strike: Strike,
    accent: f32,
    /// Neither muted nor left out by the solo of another.
    open: bool,
    solo: bool,
}
impl Settings {
    /// A pad's own way out: every pad goes through here on its way into the
    /// kit, one voice at a time. Chains of effects for single pads belong
    /// behind it: a voice knows its pad, so a host can add up the voices of
    /// each pad by themselves before they meet.
    #[inline(always)]
    fn outlet(&self, y: [f32; 2], level: f32) -> [f32; 2] {
        [y[0] * level * self.gain[0], y[1] * level * self.gain[1]]
    }
}
#[derive(Clone)]
pub struct Set {
    rate: Rate,
    base: u8,
    pub soft: bool,
    samples: Box<[Option<u16>]>,
    /// More samples of each pad, and whether they are drawn by chance.
    variants: Arc<[(Vec<u16>, bool)]>,
    /// Pads that are deactivated.
    off: Box<[bool]>,
    /// As far as they hold something.
    pads: Box<[Settings]>,
    /// Those that something else plays.
    pub chained: u128,
    /// How pads are stretched, and for how many quarter notes.
    styles: Arc<[(Option<Style>, f32)]>,
    /// What the samples of each of them are made from, and the room for it.
    kits: Arc<[Vec<Arc<Kit>>]>,
    pool: Option<Arc<Pool>>,
    bpm: f32,
}
impl Set {
    pub fn outlet(&self, pad: usize) -> [f32; 2] {
        let x = self.pads.get(pad).filter(|x| x.open);
        x.map_or([0.; 2], |x| x.gain)
    }
    /// For as many pads as there are settings for.
    pub fn new(pads: &[Pad], settings: usize) -> Self {
        let count = pads_in(settings);
        Self {
            rate: Rate::default(),
            base: 36,
            soft: false,
            samples: pads.iter().take(count).map(|p| p.sample).collect(),
            variants: match pads.iter().any(|p| !p.variants.is_empty()) {
                true => (pads.iter().map(|p| (p.variants.clone(), p.random))).collect(),
                false => Arc::new([]),
            },
            off: pads.iter().take(count).map(|p| p.off).collect(),
            pads: vec![Settings::default(); count].into(),
            chained: 0,
            styles: match pads.iter().any(|p| p.stretch.is_some()) {
                true => pads.iter().take(count).map(|p| (p.stretch, p.beats)).collect(),
                false => Arc::new([]),
            },
            kits: Arc::new([]),
            pool: None,
            bpm: 120.,
        }
    }
    /// Work out what pads sound like that are stretched as clips are, at these
    /// tempos.
    pub fn stretch(&mut self, waves: &[Wave], tempos: &[f32]) -> anyhow::Result<()> {
        let mut all = vec![];
        for (i, (style, beats)) in self.styles.iter().enumerate() {
            let (mut own, x) = (vec![], &self.pads[i]);
            if let Some(style) = style.filter(|_| x.engine == SAMPLE && x.strike.model == 0) {
                for wave in (0..=self.more(i)).filter_map(|k| self.wave(waves, i, k)) {
                    if wave.is_empty() {
                        own.clear();
                        break;
                    }
                    let z = Zone {
                        beats: *beats,
                        ..Zone::new(String::new(), 0, wave.len() as u64 / 2, 0)
                    };
                    let keys = std::iter::once(0);
                    own.push(stretched::kit(&z, style, wave, (x.tune, keys), tempos)?);
                }
            }
            all.push(own);
        }
        let kits: Vec<_> = all.iter().flatten().cloned().collect();
        if !kits.is_empty() {
            self.pool = Some(Pool::of_clips(stretched::players(&kits), kits.into()));
        }
        self.kits = all.into();
        Ok(())
    }
    fn kit(&self, pad: usize, take: usize) -> Option<&Arc<Kit>> {
        self.kits.get(pad)?.get(take)
    }
    /// How much longer than its sample a stretched pad is to be.
    fn ratio(&self, waves: &[Wave], pad: usize, take: usize) -> f64 {
        let beats = self.styles.get(pad).map_or(0., |s| s.1);
        match self.wave(waves, pad, take).filter(|_| beats > 0.) {
            Some(w) => stretched::ratio(beats, self.bpm, w.len() as u64 / 2),
            None => 1.,
        }
    }
    /// Go on after a kit whose voices still sound.
    pub fn succeed(&mut self, old: &mut Self) {
        Pool::hand(&mut self.pool, &mut old.pool);
    }
    /// Have room for the pads of more settings.
    pub fn grow(&mut self, settings: usize) {
        let mut pads = std::mem::take(&mut self.pads).into_vec();
        pads.resize(pads_in(settings).max(pads.len()), Settings::default());
        self.pads = pads.into();
    }
    pub fn read(&mut self, r: &mut Reader) {
        self.rate = r.rate();
        self.bpm = r.bpm();
        self.base = r.raw() as u8;
        self.soft = r.index() == 1;
        let level = r.gain();
        for (i, pad) in self.pads.iter_mut().enumerate() {
            if i == KNOWN {
                STACK.iter().for_each(|_| _ = r.raw());
            }
            pad.engine = r.index();
            pad.tune = r.raw();
            pad.decay = r.raw();
            pad.knobs = from_fn(|_| r.share());
            let gain = r.gain() * level;
            let pan = r.share();
            pad.gain = [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))];
            pad.choke = r.raw() as u8;
            pad.velocity = r.share();
            pad.start = r.share();
            pad.key = r.raw() as u8;
            pad.strike.model = r.index();
            pad.strike.decay = pad.decay;
            let [a, b, c, d] = pad.knobs;
            pad.strike.knobs = [a, b, c, d, r.share(), r.share()];
            pad.accent = r.share();
            pad.open = r.index() == 0;
            pad.solo = r.index() == 1;
            pad.strike.model = percussion::chosen(pad.strike.model, r.index(), r.index());
        }
        for (pad, off) in self.pads.iter_mut().zip(&self.off) {
            pad.open &= !off;
            pad.solo &= !off;
        }
        if self.pads.iter().any(|p| p.solo) {
            self.pads.iter_mut().for_each(|p| p.open &= p.solo);
        }
    }
    pub fn lower(&mut self, semitones: f32) {
        self.pads.iter_mut().for_each(|p| p.tune -= semitones);
    }
    fn wave<'a>(&self, waves: &'a [Wave], pad: usize, take: usize) -> Option<&'a Wave> {
        let sample = match take {
            0 => (*self.samples.get(pad)?)?,
            n => *self.variants.get(pad)?.0.get(n - 1)?,
        };
        waves.get(sample as usize)
    }
    /// How many samples a pad has beside its first.
    fn more(&self, pad: usize) -> usize {
        self.variants.get(pad).map_or(0, |v| v.0.len())
    }
    /// Whether the samples of some pad take turns.
    pub fn turns(&self) -> bool {
        self.variants.iter().any(|v| !v.0.is_empty() && !v.1)
    }
    /// The sample that a hit plays, from how often its key was struck before
    /// or from a number drawn for it.
    fn take(&self, pad: usize, turn: &mut u32, draw: u32) -> usize {
        let count = self.more(pad) + 1;
        if count == 1 || self.pads[pad].engine != SAMPLE || self.pads[pad].strike.model > 0 {
            return 0;
        }
        if self.variants[pad].1 {
            return ((draw as u64 * count as u64) >> 32) as usize;
        }
        *turn = turn.wrapping_add(1);
        turn.wrapping_sub(1) as usize % count
    }
    /// Frames until a pad is silent.
    fn length(&self, waves: &[Wave], pad: usize, take: usize, lowest: f32) -> u64 {
        let (s, rate) = (&self.pads[pad], self.rate);
        if s.strike.model > 0 {
            return s.strike.length(rate);
        }
        let decay = rate.ms(s.decay.max(5.));
        let frames = match s.engine {
            0 => 0.,
            SAMPLE => {
                let all = self.wave(waves, pad, take).map_or(0, |w| w.len() / 2);
                let speed = ((s.tune + lowest.min(0.) - 2.) / 12.).xexp2();
                let speed = speed * pace(rate) as f32;
                let mut all = all as f32 * (1. - s.start) / speed + rate.of(REACH) as f32;
                if let Some(kit) = self.kit(pad, take) {
                    let most = stretched::length(kit, (s.tune, lowest - 2.), rate).unwrap_or(0);
                    all = most as f32 * (1. - s.start) + rate.of(REACH) as f32;
                }
                if s.decay >= WHOLE {
                    all
                } else {
                    all.min(decay * 1.2)
                }
            }
            5 => decay * 1.2 + 0.08 * rate.f32(),
            CLASSIC => return (rate.f32() * 7. / classic_decay(s.key) * s.stretch()) as u64,
            _ => decay * 1.2,
        };
        frames as u64
    }
    pub fn layers(
        &self,
        waves: &[Wave],
        key: u8,
        (turn, draw): (&mut u32, u32),
        lowest: f32,
        out: &mut [Layer; LAYERS],
    ) -> usize {
        let pad = pad_of(self.base, key);
        let open = self.pads.get(pad).is_some_and(|p| p.open);
        let sounds = open && self.chained >> pad & 1 == 0;
        let take = match sounds {
            true => self.take(pad, turn, draw),
            false => 0,
        };
        let most = if open && self.chained >> pad & 1 != 0 {
            // Only to choke the others of its group.
            TICK as u64
        } else if open {
            self.length(waves, pad, take, lowest)
        } else {
            0
        };
        if most == 0 {
            return 0;
        }
        out[0] = Layer {
            index: pad as u16,
            part: take as u16,
            choke: self.pads[pad].choke,
            choked_by: self.pads[pad].choke,
            once: true,
            most,
            heavy: self.kit(pad, take).map_or(0, |k| k.weight()),
            ..Layer::default()
        };
        1
    }
    pub fn tail(&self, waves: &[Wave]) -> u64 {
        let all = (0..self.pads.len()).flat_map(|i| (0..=self.more(i)).map(move |k| (i, k)));
        let all = all.map(|(i, k)| self.length(waves, i, k, 0.));
        all.max().unwrap_or(0)
    }
}
impl Settings {
    fn stretch(&self) -> f32 {
        (self.decay / 400.).clamp(0.25, 4.)
    }
}

/// Partials of struck metal, as ratios.
const METAL: [f32; 6] = [1., 1.342, 1.2312, 1.6532, 1.9523, 2.1523];
#[derive(Clone)]
pub struct Sound {
    pub(super) pad: usize,
    /// Which of its samples.
    take: usize,
    at: u64,
    pitch: f32,
    /// The same as it was looked at last.
    base: f32,
    phase: [u32; 6],
    noise: Noise,
    decay: [Decay; 3],
    /// Falling pitch.
    sweep: f32,
    filter: Filter,
    tape: Tape,
    /// Plays the sample instead where that is stretched.
    desk: Option<Lease>,
    level: f32,
    pressure: f32,
    /// A drum voice, if the pad has one.
    hit: Option<Hit>,
    punch: f32,
    /// How far the pad is open at both ends of this tick.
    open: [f32; 2],
    frame: usize,
}
impl Sound {
    /// A pulse without its harmonics above hearing.
    #[inline(always)]
    fn pulse(table: &[f32; SIZE + 1], phase: u32) -> f32 {
        read(table, phase) - read(table, phase.wrapping_add(1 << 31))
    }
}
impl Voice for Sound {
    type Set = Set;
    fn new(set: &Set, p: &Program, s: &Start) -> Self {
        let pad = s.layer as usize % set.pads.len();
        let x = &set.pads[pad];
        let accent = punch(s.velocity, x.accent);
        let (c, rate) = (x.knobs[2], p.rate);
        let long = rate.ms(x.decay.max(5.));
        // How fast each part of the sound falls.
        let decay = match x.engine {
            2 => [long, rate.ms(8.), 1.],
            3 => [long * lerp(0.2, 1., c), long, rate.ms(4.)],
            4 | 8 => [long, rate.ms(6.), long * 0.5],
            5 => [long, rate.ms(9.), 1.],
            6 => [long, rate.ms(18.), 1.],
            7 => [long, rate.ms(20.), 1.],
            9 => [long, long * 0.5, rate.ms(6.)],
            _ => [long; 3],
        };
        let mut tape = Tape::default();
        let mut desk = None;
        if let (Some(kit), Some(pool)) = (set.kit(pad, s.part as usize), &set.pool) {
            let ratio = set.ratio(&p.waves, pad, s.part as usize);
            let mut own = pool.lease();
            own.begin_clip(kit, (x.tune * 100., ratio), x.start.min(0.99));
            own.look_clip(x.tune, ratio, rate);
            desk = Some(own);
        } else if x.engine == SAMPLE {
            let all = set.wave(&p.waves, pad, s.part as usize).map_or(0, |w| w.len() / 2);
            tape.at = (all as f32 * x.start.min(0.99)).floor() as f64;
        }
        Self {
            pad,
            take: s.part as usize,
            at: 0,
            pitch: s.key as f32,
            base: 0.,
            // Struck metal never starts in step.
            phase: from_fn(|i| {
                if matches!(x.engine, 4 | 8) {
                    hash(s.seed, i as u32)
                } else {
                    0
                }
            }),
            noise: Noise::at(s.seed, rate),
            decay: decay.map(Decay::new),
            sweep: 1.,
            filter: Filter::new(rate),
            tape,
            desk,
            level: match set.chained >> pad & 1 {
                0 => lerp(1., s.velocity, x.velocity) * stress(accent).0,
                _ => 0.,
            },
            pressure: 1.,
            hit: (x.strike.model > 0).then(|| Hit::new(&x.strike, s.seed, rate)),
            punch: accent,
            open: [1.; 2],
            frame: 0,
        }
    }
    fn look(&mut self, set: &Set, p: &Program, m: &Mods) {
        let x = &set.pads[self.pad];
        let [a, b, ..] = x.knobs;
        self.pitch = m.pitch - m.key as f32 + x.tune;
        self.base = self.pitch;
        self.pressure = 1. + m.pressure;
        if let Some(desk) = &mut self.desk {
            desk.look_clip(self.pitch, 1., p.rate);
        }
        let bright = m.timbre * 2. + stress(self.punch).1;
        self.open = [self.open[1], f32::from(x.open)];
        self.frame = 0;
        if let Some(hit) = &mut self.hit {
            hit.look(&x.strike, self.pitch, bright);
            return;
        }
        let up = |low: f32, high: f32, t: f32| low * (high / low).xpowf(t) * bright.xexp2();
        let (mode, cutoff, resonance) = match x.engine {
            SAMPLE => (
                0,
                if a >= 0.5 {
                    20_000.
                } else {
                    up(200., 20_000., a * 2.)
                },
                0.,
            ),
            3 => (3, up(400., 6_000., b), 0.1),
            4 => (3, up(3_000., 12_000., b), 0.15),
            5 => (2, up(600., 2_600., b), 0.35),
            6 => (0, up(300., 6_000., 0.5), 0.),
            7 => (2, up(500., 5_000., b), 0.3),
            8 => (3, up(1_500., 9_000., b), 0.1),
            _ => (0, 20_000., 0.),
        };
        self.filter.tune(mode, cutoff, resonance, 0.);
        let time = match x.engine {
            2 => lerp(8., 90., b),
            6 => lerp(10., 160., b),
            9 => 10.,
            _ => 1.,
        };
        self.sweep *= (-(TICK as f32) / p.rate.ms(time)).xexp();
    }
    fn rush(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]], rush: Rushes) {
        let x = &set.pads[self.pad];
        match &mut self.hit {
            Some(hit) => hit.rush(&x.strike, rush.pitch, out),
            None => runs(rush.pitch, out.len(), |part, by| {
                if let Some(by) = by {
                    self.pitch = self.base + by;
                }
                let n = part.len() as u64;
                self.sources(set, p, &mut out[part]);
                self.at += n;
            }),
        }
        self.strip(x, out);
    }
}
impl Sound {
    /// What the engines make, ahead of the strip of the pad.
    fn sources(&mut self, set: &Set, p: &Program, out: &mut [[f32; 2]]) {
        let x = &set.pads[self.pad];
        let [a, b, c, d] = x.knobs;
        let t = tables();
        let rate = p.rate;
        let hertz = |f: f32| f / rate.f32() * (self.pitch / 12.).xexp2();
        let drive = |x: f32, d: f32| {
            if d > 0. {
                soften(x * (1. + d * 8.)) / (1. + d * 8.).sqrt()
            } else {
                x
            }
        };
        match x.engine {
            SAMPLE => {
                if let Some(desk) = &mut self.desk {
                    let by = self.pitch - self.base;
                    let rush = if by == 0. { 1. } else { (by as f64 / 12.).xexp2() };
                    desk.play_clip(rush, out);
                } else if let Some(wave) = set.wave(&p.waves, self.pad, self.take) {
                    let reel = Reel {
                        start: 0,
                        end: wave.len() as u64 / 2,
                        repeat: None,
                        fade: 0,
                    };
                    let speed = (self.pitch as f64 / 12.).xexp2() * pace(rate);
                    self.tape.play(wave, &reel, speed, out);
                }
                self.filter.run(out);
                for y in out.iter_mut() {
                    let fall = if x.decay >= WHOLE {
                        1.
                    } else {
                        self.decay[0].next()
                    };
                    *y = y.map(|x| drive(x, b) * fall);
                }
            }
            2 | 6 => {
                let (root, octaves) = if x.engine == 2 {
                    (49., a * 5.)
                } else {
                    (98., a * 2.)
                };
                let add = step(hertz(root) * (octaves * self.sweep).xexp2());
                let mut side = [[0f32; 2]; TICK];
                let side = &mut side[..out.len()];
                for y in side.iter_mut() {
                    let hit = self.noise.white() * self.decay[1].next();
                    *y = [hit * c * 0.8; 2];
                }
                self.filter.run(side);
                for (y, hit) in out.iter_mut().zip(side) {
                    let tone = read(&t.sine, self.phase[0]) * self.decay[0].next();
                    self.phase[0] = self.phase[0].wrapping_add(add);
                    let z = drive(tone * 0.95 + hit[0], d) * 0.95;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            3 => {
                let adds = [185., 330.].map(|f| step(hertz(f) * (0.6 * self.sweep).xexp2()));
                let mut side = [[0f32; 2]; TICK];
                let side = &mut side[..out.len()];
                for y in side.iter_mut() {
                    *y = [self.noise.white() * self.decay[1].next(); 2];
                }
                self.filter.run(side);
                for (y, snap) in out.iter_mut().zip(side) {
                    let body = read(&t.sine, self.phase[0]) + 0.6 * read(&t.sine, self.phase[1]);
                    for (p, add) in self.phase.iter_mut().zip(adds) {
                        *p = p.wrapping_add(add);
                    }
                    let body = body * self.decay[0].next() * (1. - 0.6 * a) * 0.7;
                    let z = drive(body + snap[0] * a * 1.1, d) * 0.9;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            4 | 8 => {
                let root = if x.engine == 4 { 540. } else { 330. };
                let shares: [f32; 6] =
                    from_fn(|i| hertz(root * lerp(1., METAL[i], 0.6 + 0.8 * d.max(0.5))));
                let steps = shares.map(step);
                let saws = shares.map(|s| t.saw.at(level(s)));
                let long = x.engine == 8;
                for y in out.iter_mut() {
                    let mut metal = [0f32; 2];
                    for i in 0..6 {
                        let z = Self::pulse(saws[i], self.phase[i]);
                        self.phase[i] = self.phase[i].wrapping_add(steps[i]);
                        // Partials lean to both sides.
                        let side = if i % 2 == 0 { d } else { -d } * 0.5;
                        metal[0] += z * (1. - side);
                        metal[1] += z * (1. + side);
                    }
                    let hiss = self.noise.white();
                    let fall = self.decay[0].next();
                    let tick = self.decay[1].next() * c;
                    let air = if long { self.decay[2].next() * c } else { 0. };
                    *y = metal.map(|m| {
                        let z = lerp(hiss, m * 0.3, a);
                        z * fall * (1. - 0.3 * air) + hiss * (tick + air * fall) * 0.6
                    });
                }
                self.filter.run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| x * 0.9));
            }
            5 => {
                // A few hands, then the room.
                let gap = rate.ms(lerp(4., 18., a));
                for (i, y) in out.iter_mut().enumerate() {
                    let at = (self.at + i as u64) as f32;
                    let hand = (at / gap).floor();
                    let burst = if hand < 3. {
                        (-(at - hand * gap) / rate.ms(2.5)).xexp()
                    } else {
                        0.
                    };
                    let tail = if at >= 3. * gap {
                        self.decay[0].next() * lerp(0.35, 1., c)
                    } else {
                        0.
                    };
                    let level = burst + tail;
                    let (l, r) = (self.noise.white(), self.noise.white());
                    *y = [l * level, lerp(l, r, d) * level];
                }
                self.filter.run(out);
                out.iter_mut().for_each(|y| *y = y.map(|x| x * 1.6));
            }
            7 => {
                let shares = [560., 560. * lerp(1.25, 1.7, a)].map(hertz);
                let steps = shares.map(step);
                let saws = shares.map(|s| t.saw.at(level(s)));
                for y in out.iter_mut() {
                    let mut z = 0.;
                    for i in 0..2 {
                        z += Self::pulse(saws[i], self.phase[i]);
                        self.phase[i] = self.phase[i].wrapping_add(steps[i]);
                    }
                    let level = self.decay[0].next() * lerp(1., 0.45, c) + self.decay[1].next() * c;
                    *y = [z * level * 0.6; 2];
                }
                self.filter.run(out);
                out.iter_mut()
                    .for_each(|y| *y = y.map(|x| drive(x * 1.2, d) * 0.8));
            }
            9 => {
                let root = hertz(820.) * (0.4 * self.sweep).xexp2();
                let steps = [step(root), step(root * lerp(1.3, 3.2, a))];
                for y in out.iter_mut() {
                    let low = read(&t.sine, self.phase[0]) * self.decay[0].next();
                    let high = read(&t.sine, self.phase[1]) * self.decay[1].next() * b;
                    let hit = self.noise.next(0.5) * self.decay[2].next() * c;
                    for (p, add) in self.phase.iter_mut().zip(steps) {
                        *p = p.wrapping_add(add);
                    }
                    let z = drive(low * 0.7 + high * 0.5 + hit * 0.6, d) * 0.9;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            CLASSIC => {
                let fall = classic_decay(x.key) / x.stretch();
                for (i, y) in out.iter_mut().enumerate() {
                    let i = self.at + i as u64;
                    let level = (-fall * (i as f32 / rate.f32())).xexp() * 0.7;
                    let z = classic(x.key, i, rate) * level;
                    *y = [y[0] + z, y[1] + z];
                }
            }
            _ => {}
        }
    }
    /// Level, place and mute of the pad.
    fn strip(&mut self, x: &Settings, out: &mut [[f32; 2]]) {
        let level = self.level * self.pressure;
        for y in out.iter_mut() {
            *y = x.outlet(*y, level);
        }
        if self.open != [1.; 2] {
            // A pad that is muted while it rings fades over a tick.
            for (i, y) in out.iter_mut().enumerate() {
                let t = (self.frame + i) as f32 / TICK as f32;
                let open = lerp(self.open[0], self.open[1], t);
                *y = y.map(|y| y * open);
            }
        }
        self.frame += out.len();
    }
}

#[cfg(test)]
#[path = "before_drums.rs"]
mod before;
