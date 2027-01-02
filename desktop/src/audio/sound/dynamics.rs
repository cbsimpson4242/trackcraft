// SPDX-License-Identifier: GPL-3.0-or-later
//! Compressor, two-way dynamics, expander, multiband compressor, de-esser and
//! true-peak limiter.
use super::{
    colour::{bend, Block},
    conv::{dot, Bank},
    kit::{choice, on, sinc, whole, Cell},
    over::Over,
    *,
};

const ATTACK: Spec = log("Attack", 0.02, 300., 10., Ms);
const RELEASE: Spec = log("Release", 5., 5000., 120., Ms);
const KNEE: Spec = lin("Knee", 0., 36., 6., Db);
const LINK: Spec = lin("Link", 0., 1., 1., Percent);
const LOW: Spec = log("SC low cut", 20., 2000., 20., Hz);
const HIGH: Spec = log("SC high cut", 200., 20000., 20000., Hz);
const KEY: Spec = pick("Key", KEYS, 0);
const LISTEN: Spec = lin("SC listen", 0., 1., 0., Switch);
const DETECT: Spec = pick("Detector", &["Peak", "RMS"], 0);
const WINDOW: Spec = log("RMS window", 1., 300., 30., Ms);
const AHEAD: Spec = pick("Look-ahead", AHEADS, 0).fixed();
const KEYS: &[&str] = &["Input", "Sidechain"];
const AHEADS: &[&str] = &["Off", "1 ms", "2 ms", "5 ms", "10 ms"];
/// Look-ahead in frames at the rate of files, all of them whole ticks.
pub(super) const FRAMES: [usize; 5] = [0, 48, 96, 240, 480];
/// The same at another rate, rounded up to whole ticks there.
fn ahead(rate: Rate, n: usize) -> usize {
    whole(rate.of(FRAMES[n]))
}
/// How attack and release move, not where they lead.
pub const CHARACTERS: &[&str] = &["Clean", "Punch", "Opto", "Glue", "Smooth"];

pub(super) const COMP: &[Spec] = &[
    MIX,
    lin("Threshold", -60., 0., -18., Db),
    log("Ratio", 1., 50., 4., Ratio),
    KNEE,
    ATTACK,
    RELEASE,
    lin("Make-up", -12., 36., 0., Db),
    lin("Auto make-up", 0., 1., 0., Switch),
    pick("Character", CHARACTERS, 0),
    lin("Range", 0., 60., 60., Db),
    DETECT,
    WINDOW,
    LINK,
    LOW,
    HIGH,
    KEY,
    LISTEN,
    AHEAD,
    // How far three bands decide together instead of the loudest one alone.
    lin("Band detect", 0., 1., 0., Percent).later(),
    log("Low timing", 0.25, 4., 1., Number).later(),
    log("High timing", 0.25, 4., 1., Number).later(),
    pick("Ratio by", &["Ratio", "Slope"], 0).later(),
    // Share of what is over the threshold that is taken away. More than all
    // of it, and less than nothing.
    lin("Slope", -1., 2., 0.75, Percent).later(),
    pick("Colour type", COLOURS, 0).later(),
    lin("Colour", 0., 1., 0., Percent).later(),
    keyed::LINE_UP,
];
/// Places of those that came later.
pub(super) const DETECT_BANDS: usize = 18;
pub(super) const TIMING: usize = 19;
pub(super) const RATIO_BY: usize = 21;
pub(super) const SLOPE: usize = 22;
pub(super) const COLOUR_TYPE: usize = 23;
pub(super) const COLOUR: usize = 24;
const COLOURS: &[&str] = &["Tape", "Tube", "Iron", "Edge"];
/// The curves behind them, as the saturator has them.
const BENDS: [usize; 4] = [2, 1, 4, 5];
/// Crossovers of the detector's bands.
const EDGES: [f64; 2] = [200., 2800.];
/// Bands of the same loudness are heard as loud as their sum.
const SHARE_DB: f32 = 4.7712;
/// What the colour stage makes of a level at an amount.
#[inline]
fn coloured(kind: usize, x: f32, amount: f32) -> f32 {
    let drive = amp(12. * amount);
    let kind = BENDS[kind.min(3)];
    // Quiet sound comes up by about as much as the loudest goes down.
    bend(kind, x * drive) / drive.xpowf(0.7)
}
/// Share of the overshoot that is taken away.
fn slope(p: &[f32]) -> f32 {
    if choice(p[RATIO_BY]) == 1 {
        p[SLOPE]
    } else {
        1. - 1. / p[2]
    }
}
pub(super) const UPDOWN: &[Spec] = &[
    MIX,
    lin("Down thresh", -60., 0., -18., Db),
    log("Down ratio", 1., 50., 3., Ratio),
    lin("Up thresh", -80., 0., -36., Db),
    log("Up ratio", 1., 20., 2., Ratio),
    lin("Up range", 0., 36., 12., Db),
    lin("Floor", -100., -40., -72., Db),
    KNEE,
    log("Attack", 0.02, 300., 15., Ms),
    log("Release", 5., 5000., 150., Ms),
    lin("Output", -24., 24., 0., Db),
    DETECT,
    WINDOW,
    LINK,
    LOW,
    HIGH,
    KEY,
    LISTEN,
    AHEAD,
    keyed::LINE_UP,
];
pub(super) const EXPAND: &[Spec] = &[
    MIX,
    lin("Threshold", -80., 0., -40., Db),
    log("Ratio", 1., 50., 2., Ratio),
    lin("Range", 0., 90., 40., Db),
    KNEE,
    log("Attack", 0.02, 300., 1., Ms),
    lin("Hold", 0., 500., 20., Ms),
    RELEASE,
    lin("Output", -24., 24., 0., Db),
    DETECT,
    WINDOW,
    LINK,
    LOW,
    HIGH,
    KEY,
    LISTEN,
    AHEAD,
    keyed::LINE_UP,
];
pub(super) const ESS: &[Spec] = &[
    MIX,
    log("Frequency", 1000., 16000., 6000., Hz),
    lin("Threshold", -60., 0., -28., Db),
    lin("Range", 0., 30., 12., Db),
    log("Attack", 0.02, 50., 0.5, Ms),
    log("Release", 5., 1000., 60., Ms),
    pick("Mode", &["Split", "Wide"], 0),
    // Compare the band with the whole signal, so loudness does not matter.
    lin("Relative", 0., 1., 0., Switch),
    LINK,
    LISTEN,
    pick("Look-ahead", AHEADS, 1).fixed(),
    keyed::LINE_UP,
];
/// Bands of the multiband compressor and where their parameters begin.
pub const SPLITS: usize = 4;
pub const FIRST: usize = 9;
pub const STEP: usize = 6;
pub(super) const MULTI: &[Spec] = &[
    MIX,
    pick("Bands", &["3", "4"], 0).fixed(),
    pick("Phase", &["Minimum", "Linear"], 0).fixed(),
    log("Cross 1", 40., 1000., 160., Hz),
    log("Cross 2", 200., 6000., 2000., Hz),
    log("Cross 3", 1000., 16000., 7000., Hz),
    KNEE,
    LINK,
    lin("Output", -24., 24., 0., Db),
    lin("1 Threshold", -60., 0., -20., Db),
    log("1 Ratio", 1., 50., 2., Ratio),
    log("1 Attack", 0.02, 300., 30., Ms),
    log("1 Release", 5., 5000., 200., Ms),
    lin("1 Gain", -24., 24., 0., Db),
    pick("1 State", STATES, 0),
    lin("2 Threshold", -60., 0., -20., Db),
    log("2 Ratio", 1., 50., 2., Ratio),
    log("2 Attack", 0.02, 300., 15., Ms),
    log("2 Release", 5., 5000., 150., Ms),
    lin("2 Gain", -24., 24., 0., Db),
    pick("2 State", STATES, 0),
    lin("3 Threshold", -60., 0., -20., Db),
    log("3 Ratio", 1., 50., 2., Ratio),
    log("3 Attack", 0.02, 300., 8., Ms),
    log("3 Release", 5., 5000., 100., Ms),
    lin("3 Gain", -24., 24., 0., Db),
    pick("3 State", STATES, 0),
    lin("4 Threshold", -60., 0., -20., Db),
    log("4 Ratio", 1., 50., 2., Ratio),
    log("4 Attack", 0.02, 300., 4., Ms),
    log("4 Release", 5., 5000., 80., Ms),
    lin("4 Gain", -24., 24., 0., Db),
    pick("4 State", STATES, 0),
];
const STATES: &[&str] = &["On", "Solo", "Mute", "Bypass"];
pub(super) const LIMIT: &[Spec] = &[
    lin("Ceiling", -24., 0., -1., Db),
    lin("Input", 0., 36., 0., Db),
    log("Release", 1., 2000., 100., Ms),
    pick("Shape", &["Smooth", "Fast", "Automatic"], 0),
    LINK,
    pick("Look-ahead", &["1 ms", "2 ms", "5 ms", "10 ms"], 1).fixed(),
];

/// Whether the parameter for the key asks for the sidechain.
pub(super) fn listens(specs: &[Spec], p: &[f32]) -> bool {
    outside(specs).is_some_and(|i| choice(p[i]) == 1)
}
/// Which one that is, for a device that has it.
pub(super) fn outside(specs: &[Spec]) -> Option<usize> {
    specs.iter().position(|s| s.unit == Choice(KEYS))
}
pub(super) fn latency(kind: Kind, p: &[f32], rate: Rate) -> usize {
    match kind {
        Kind::TruePeak => ahead(rate, choice(p[5]).min(3) + 1) + HALF,
        Kind::Multiband if choice(p[2]) == 1 => linear_late(rate),
        Kind::Multiband => 0,
        _ => ahead(rate, choice(p[kind.first() - 1]).min(4)),
    }
}

// ------------------------------------------------------------------- curves

/// How far `level` is over a threshold with a rounded corner.
fn over(level: f32, threshold: f32, knee: f32) -> f32 {
    let x = level - threshold;
    if 2. * x <= -knee {
        0.
    } else if 2. * x < knee {
        (x + knee / 2.).powi(2) / (2. * knee)
    } else {
        x
    }
}
/// Gain in decibels a settled device gives a steady level, without output
/// gain. The processors and the drawing both use this.
pub fn gain(kind: Kind, p: &[f32], level: f32) -> f32 {
    match kind {
        Kind::CompPlus => -(over(level, p[1], p[3]) * slope(p)).clamp(-p[9], p[9]),
        Kind::UpDown => {
            let down = over(level, p[1], p[7]) * (1. - 1. / p[2]);
            // Boost below the threshold, and let go again under the floor.
            let up = (over(-level, -p[3], p[7]) * (1. - 1. / p[4])).min(p[5]);
            let fade = ((level - p[6]) / 12. + 1.).clamp(0., 1.);
            up * fade - down
        }
        Kind::Expander => -(over(-level, -p[1], p[4]) * (p[2] - 1.)).min(p[3]),
        _ => 0.,
    }
}
/// Static make-up of a compressor: half of what it takes from full scale.
pub fn makeup(p: &[f32]) -> f32 {
    p[6] + if on(p[7]) {
        -0.5 * gain(Kind::CompPlus, p, 0.)
    } else {
        0.
    }
}

// ------------------------------------------------------------------- timing

/// Moves a gain change in decibels towards its target, more of it with the
/// attack and less of it with the release.
#[derive(Clone, Copy, Default)]
struct Ride {
    now: f32,
    slow: f32,
    stage: f32,
    /// Frames until the first stage of the second character looks again.
    wait: u8,
}
/// Rates of one tick, from times in milliseconds.
#[derive(Clone, Copy, Default)]
struct Rates {
    kind: usize,
    attack: f32,
    release: f32,
    /// Slower companions for the characters that have two speeds.
    late: [f32; 2],
    memory: f32,
    /// The attack of a stage that looks at every `fold`th frame.
    first: f32,
    fold: u8,
}
impl Rates {
    fn new(rate: Rate, kind: usize, attack: f32, release: f32) -> Self {
        let pole = |ms: f32| pole(rate, ms);
        // Two poles in a row reach 63 percent after 2.146 of their times.
        let two = if kind == 4 { 1. / 2.146 } else { 1. };
        Self {
            kind,
            attack: pole(attack * two),
            release: pole(release * two),
            late: [pole(attack * 10.), pole(release * 4.)],
            memory: pole(1500.),
            first: (self::pole(rate.base(), attack) * 2.).min(1.),
            fold: rate.fold() as u8,
        }
    }
}
impl Ride {
    fn follow(now: &mut f32, target: f32, up: f32, down: f32) {
        let rate = if target < *now { up } else { down };
        *now = flush(*now + (target - *now) * rate);
    }
    fn to(&mut self, target: f32, r: &Rates) -> f32 {
        match r.kind {
            // Lets the first moments of a hit through, then closes fully.
            1 => {
                // It lets go at once, so how far it gets hangs on how often it
                // looks. That is as often as at the rate of files.
                let attack = (r.attack * 2.).min(1.);
                if self.wait == 0 {
                    Self::follow(&mut self.stage, target, r.first, 1.);
                    self.wait = r.fold;
                }
                self.wait -= 1;
                Self::follow(&mut self.now, self.stage, attack, r.release);
            }
            // A cell that has been lit for longer takes longer to darken.
            2 => {
                let lit = (self.now.abs() / 12.).min(1.);
                self.slow = flush(self.slow + (lit - self.slow) * r.memory);
                let release = r.release * 2. / (1. + 5. * self.slow);
                Self::follow(&mut self.now, target, r.attack, release);
            }
            // A quick part rides on top of a slow one.
            3 => {
                Self::follow(&mut self.slow, target, r.late[0], r.late[1]);
                let rest = (target - self.slow).min(0.);
                Self::follow(&mut self.stage, rest, r.attack, r.release);
                self.now = self.slow + self.stage;
            }
            4 => {
                Self::follow(&mut self.stage, target, r.attack, r.release);
                Self::follow(&mut self.now, self.stage, r.attack, r.release);
            }
            _ => Self::follow(&mut self.now, target, r.attack, r.release),
        }
        self.now
    }
}

/// Level of one channel in decibels. RMS reads a sine like its peak.
#[derive(Clone, Copy, Default)]
struct Detector(f32);
impl Detector {
    fn level(&mut self, x: f32, window: Option<f32>) -> f32 {
        let power = match window {
            None => x * x,
            Some(rate) => {
                self.0 = flush(self.0 + (x * x - self.0) * rate);
                2. * self.0
            }
        };
        10. * power.max(1e-12).xlog10()
    }
}

// ------------------------------------------------- compressor and relatives

/// Three bands of a key with a level and a gain each.
#[derive(Default)]
struct Several {
    cuts: [Cell; 4],
    detect: [[Detector; 2]; 3],
    ride: [[Ride; 2]; 3],
    rates: [Rates; 3],
    level: [[f32; 2]; 3],
}
impl Several {
    fn new(rate: Rate) -> Self {
        let mut s = Self::default();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        for (i, c) in s.cuts.iter_mut().enumerate() {
            c.plain(rate, i % 2 == 1, EDGES[i / 2], q);
        }
        s
    }
    fn hear(&mut self, k: [f32; 2], window: Option<f32>, link: f32) {
        for ch in 0..2 {
            let x = k[ch] as f64;
            let [low, above, below, high] = &mut self.cuts;
            let middle = above.run(ch, x);
            let parts = [low.run(ch, x), below.run(ch, middle), high.run(ch, x)];
            for (b, x) in parts.into_iter().enumerate() {
                self.level[b][ch] = self.detect[b][ch].level(x as f32, window) + SHARE_DB;
            }
        }
        self.cuts.iter_mut().for_each(Cell::rest);
        for level in &mut self.level {
            let loudest = level[0].max(level[1]);
            level.iter_mut().for_each(|l| *l += (loudest - *l) * link);
        }
    }
    /// Gain of one side that all bands agree on.
    fn gain(&mut self, now: &[f32], ch: usize, way: f32) -> f32 {
        let mut sum = 0.;
        for b in 0..3 {
            let target = gain(Kind::CompPlus, now, self.level[b][ch]);
            sum += self.ride[b][ch].to(target * way, &self.rates[b]) * way;
        }
        sum / 3.
    }
}
/// A bend behind the gain, at twice the rate and without delay.
struct Colour {
    over: Over,
    block: Block,
    /// How much of it is heard, which follows the setting in twenty
    /// milliseconds at the fastest. None before the start.
    share: Option<f32>,
    by: f32,
}
impl Colour {
    /// The smallest amounts lead over from the sound as it is.
    fn step(&mut self, amount: f32) -> f32 {
        let want = (amount * 10.).min(1.);
        let by = self.by;
        let share = self.share.map_or(want, |s| s + (want - s).clamp(-by, by));
        self.share = Some(share);
        share
    }
}

pub(super) struct Dynamics {
    kind: Kind,
    several: Option<Box<Several>>,
    colour: Option<Box<Colour>>,
    /// Minus one while the device raises what is over the threshold.
    way: f32,
    gains: [f32; 2],
    ahead: Wait,
    cuts: [Cell; 2],
    detect: [Detector; 2],
    ride: [Ride; 2],
    hold: [f32; 2],
    rates: Rates,
    last: [f32; 4],
    /// Deepest change since the last look, and the level heard.
    shown: [f32; 2],
    /// Automatic make-up in decibels and share of the detector's signal, both
    /// on their way to what is set.
    auto: f32,
    listen: f32,
    fresh: bool,
}
impl Dynamics {
    pub fn new(kind: Kind, p: &[f32], rate: Rate) -> Self {
        let more = kind == Kind::CompPlus;
        Self {
            kind,
            several: more.then(|| Box::new(Several::new(rate))),
            colour: more.then(|| {
                Box::new(Colour {
                    over: Over::new(0, 1),
                    block: Block::new(rate),
                    share: None,
                    by: 1. / (0.02 * rate.f32()),
                })
            }),
            way: 1.,
            gains: [0.; 2],
            ahead: Wait::new(latency(kind, p, rate)),
            cuts: Default::default(),
            detect: Default::default(),
            ride: Default::default(),
            hold: [0.; 2],
            rates: Rates::default(),
            last: [f32::NAN; 4],
            shown: [0., -120.],
            auto: 0.,
            listen: 0.,
            fresh: true,
        }
    }
    /// Positions of attack and of the detector's block.
    fn places(&self) -> (usize, usize) {
        match self.kind {
            Kind::CompPlus => (4, 10),
            Kind::UpDown => (8, 11),
            _ => (5, 9),
        }
    }
}
impl Device for Dynamics {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        let (time, side) = self.places();
        let release = if self.kind == Kind::Expander {
            7
        } else {
            time + 1
        };
        let character = if self.kind == Kind::CompPlus {
            choice(p[8])
        } else {
            0
        };
        self.rates = Rates::new(t.rate, character, p[time], p[release]);
        if let Some(s) = &mut self.several {
            // The middle keeps the times as they are set.
            for (rates, by) in s.rates.iter_mut().zip([p[TIMING], 1., p[TIMING + 1]]) {
                *rates = Rates::new(t.rate, character, p[time] * by, p[release] * by);
            }
        }
        let cuts = [p[side + 3], p[side + 4]];
        if self.last[..2] != cuts {
            let q = std::f64::consts::FRAC_1_SQRT_2;
            self.last[..2].copy_from_slice(&cuts);
            self.cuts[0].plain(t.rate, true, cuts[0] as f64, q);
            self.cuts[1].plain(t.rate, false, cuts[1].min(20000.) as f64, q);
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let (_, side) = self.places();
        let q = p.to;
        let window = (choice(q[side]) == 1).then(|| pole(p.rate, q[side + 1]));
        let link = q[side + 2];
        let (low, high) = (q[side + 3] > 20.5, q[side + 4] < 19_990.);
        let external = choice(q[side + 5]) == 1;
        let listen = f32::from(on(q[side + 6]));
        let glide = if self.fresh { 1. } else { pole(p.rate, 8.) };
        self.fresh = false;
        let level_at = |i: usize| match self.kind {
            Kind::CompPlus => p.get(6, i),
            Kind::UpDown => p.get(10, i),
            _ => p.get(8, i),
        };
        let auto = if self.kind == Kind::CompPlus {
            makeup(q) - q[6]
        } else {
            0.
        };
        let mut key = [0f32; TICK * 2];
        let key = &mut key[..buf.len()];
        for (i, k) in key.chunks_exact_mut(2).enumerate() {
            let x = match cue.through(i) {
                Some(key) => key,
                None if external => cue.key(i),
                None => [buf[i * 2], buf[i * 2 + 1]],
            };
            for ch in 0..2 {
                let mut v = x[ch] as f64;
                if low {
                    v = self.cuts[0].run(ch, v);
                }
                if high {
                    v = self.cuts[1].run(ch, v);
                }
                k[ch] = v as f32;
            }
        }
        self.cuts.iter_mut().for_each(Cell::rest);
        self.ahead.run(buf);
        // Parameters glide, so take them once for each frame.
        let mut now = [0f32; 32];
        let used = |n: usize| self.kind == Kind::CompPlus && p.from[n].max(q[n]) > 0.;
        let banded = used(DETECT_BANDS);
        let waits = |c: &Colour| c.share.is_some_and(|s| s > 0.);
        let coloured_now = used(COLOUR) || self.colour.as_deref().is_some_and(waits);
        if let Some(c) = self.colour.as_mut().filter(|_| !coloured_now) {
            c.share = Some(0.);
        }
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            for (n, v) in now.iter_mut().enumerate().take(q.len()) {
                *v = p.get(n, i);
            }
            let k = [key[i * 2], key[i * 2 + 1]];
            let mut level = [0, 1].map(|ch| self.detect[ch].level(k[ch], window));
            let loudest = level[0].max(level[1]);
            self.auto = flush(self.auto + (auto - self.auto) * glide);
            self.listen = flush(self.listen + (listen - self.listen) * glide);
            let output = amp(level_at(i) + self.auto);
            if self.kind == Kind::CompPlus {
                let way = if slope(&now) < 0. { -1. } else { 1. };
                if way != self.way {
                    // The attack is the way away from no change at all.
                    self.way = way;
                    let several = self.several.iter_mut().flat_map(|s| s.ride.iter_mut());
                    for r in several.flatten().chain(&mut self.ride) {
                        (r.now, r.slow, r.stage) = (-r.now, -r.slow, -r.stage);
                    }
                }
            }
            if let Some(s) = self.several.as_mut().filter(|_| banded) {
                s.hear(k, window, link);
            }
            let colour = self.colour.as_mut().filter(|_| coloured_now);
            let share = colour.map_or(0., |c| c.step(now[COLOUR]));
            for ch in 0..2 {
                level[ch] += (loudest - level[ch]) * link;
                let mut target = gain(self.kind, &now, level[ch]);
                if self.kind == Kind::Expander {
                    // Open quickly, stay a while, close slowly.
                    let open = target > self.ride[ch].now;
                    if open || target > -0.1 {
                        self.hold[ch] = q[6] * p.rate.f32() / 1000.;
                    } else if self.hold[ch] > 0. {
                        self.hold[ch] -= 1.;
                        target = self.ride[ch].now;
                    }
                    let rate = if open {
                        self.rates.attack
                    } else {
                        self.rates.release
                    };
                    let ride = &mut self.ride[ch];
                    ride.now = flush(ride.now + (target - ride.now) * rate);
                } else {
                    self.ride[ch].to(target * self.way, &self.rates);
                }
                let mut gain = self.ride[ch].now * self.way;
                if let Some(s) = self.several.as_mut().filter(|_| banded) {
                    let all = s.gain(&now, ch, self.way);
                    gain += (all - gain) * now[DETECT_BANDS];
                }
                self.gains[ch] = gain;
                let mut x = f[ch] * amp(gain);
                if let Some(c) = self.colour.as_mut().filter(|_| coloured_now) {
                    let (kind, amount) = (choice(q[COLOUR_TYPE]), now[COLOUR]);
                    let bent = c.over.run(ch, x, &mut |v| coloured(kind, v, amount));
                    let bent = c.block.run(ch, bent);
                    x += (bent - x) * share;
                }
                let y = x * output;
                f[ch] = y + (k[ch] - y) * self.listen;
            }
            let [a, b] = self.gains;
            let deepest = if a.abs() > b.abs() { a } else { b };
            if deepest.abs() >= self.shown[0].abs() {
                self.shown[0] = deepest;
            }
            self.shown[1] = self.shown[1].max(loudest);
        }
    }
    fn show(&mut self, tap: &Tap) {
        tap.level(0, self.shown[0]);
        tap.level(1, self.shown[1]);
        self.shown = [self.gains[0], self.shown[1] - tap.rate().step(0.02)];
    }
}

// ----------------------------------------------------------------- de-esser

pub(super) struct Ess {
    ahead: Wait,
    /// Two high-pass sections make the detector's band.
    band: [Cell; 2],
    /// Tuning and states of the shelf that turns the treble down.
    g: f64,
    state: [[f64; 2]; 2],
    ride: [Ride; 2],
    body: [f32; 2],
    last: f32,
    shown: f32,
    listen: f32,
}
impl Ess {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        Self {
            ahead: Wait::new(latency(Kind::DeEsser, p, rate)),
            band: Default::default(),
            g: 0.,
            state: [[0.; 2]; 2],
            ride: Default::default(),
            body: [0.; 2],
            last: 0.,
            shown: 0.,
            listen: 0.,
        }
    }
}
impl Device for Ess {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        if self.last != p[1] {
            self.last = p[1];
            let hz = p[1] as f64;
            self.band[0].plain(t.rate, true, hz, 0.5412);
            self.band[1].plain(t.rate, true, hz, 1.3066);
            self.g = (std::f64::consts::PI * hz * 0.8 / t.rate.f64()).xtan();
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let q = p.to;
        let pole = |ms: f32| pole(p.rate, ms);
        let (attack, release) = (pole(q[4]), pole(q[5]));
        let (wide, relative, listen) = (choice(q[6]) == 1, on(q[7]), on(q[9]));
        let slow = pole(80.);
        // The level of the whole goes by the same signal as that of the band.
        let mut heard = [0f32; TICK * 2];
        let heard = &mut heard[..buf.len()];
        heard.copy_from_slice(buf);
        for (i, x) in heard.chunks_exact_mut(2).enumerate() {
            if let Some(key) = cue.through(i) {
                x.copy_from_slice(&key);
            }
        }
        let mut key = [0f32; TICK * 2];
        for (i, x) in heard.iter().enumerate() {
            let [a, b] = &mut self.band;
            key[i] = b.run(i % 2, a.run(i % 2, *x as f64)) as f32;
        }
        let mut level = [0f32; TICK * 2];
        for (i, x) in heard.iter().enumerate() {
            let body = &mut self.body[i % 2];
            *body = flush(*body + (x * x - *body) * slow);
            level[i] = 20. * key[i].abs().max(1e-6).xlog10();
            if relative {
                // The band against the signal's own loudness.
                level[i] -= 10. * (2. * *body).max(1e-9).xlog10();
            }
        }
        self.band.iter_mut().for_each(Cell::rest);
        self.ahead.run(buf);
        let (k, g) = (std::f64::consts::SQRT_2, self.g);
        let a = 1. / (1. + g * (g + k));
        let turn = pole(8.);
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let own = [level[i * 2], level[i * 2 + 1]];
            let loudest = own[0].max(own[1]);
            self.listen = flush(self.listen + (f32::from(listen) - self.listen) * turn);
            for ch in 0..2 {
                let level = own[ch] + (loudest - own[ch]) * q[8];
                let target = -(over(level, p.get(2, i), 6.) * 0.8).min(p.get(3, i));
                Ride::follow(&mut self.ride[ch].now, target, attack, release);
                let gain = amp(self.ride[ch].now) as f64;
                let x = f[ch] as f64;
                // Runs always, so switching over finds it settled.
                let s = &mut self.state[ch];
                let v3 = x - s[1];
                let v1 = a * s[0] + g * a * v3;
                let v2 = s[1] + g * a * s[0] + g * g * a * v3;
                *s = [2. * v1 - s[0], 2. * v2 - s[1]];
                let y = if wide {
                    (x * gain) as f32
                } else {
                    // Fixed poles and this middle gain keep the shelf smooth
                    // however fast its height moves. At unity it is the input.
                    (gain * x + (((2. * gain).sqrt()) - k * gain) * v1 + (1. - gain) * v2) as f32
                };
                f[ch] = y + (key[i * 2 + ch] - y) * self.listen;
            }
            self.shown = self.shown.min(self.ride[0].now).min(self.ride[1].now);
        }
        for s in self.state.iter_mut().flatten() {
            if s.abs() < 1e-25 {
                *s = 0.;
            }
        }
    }
    fn show(&mut self, tap: &Tap) {
        tap.level(0, self.shown);
        self.shown = self.ride[0].now;
    }
}

// ---------------------------------------------------------------- multiband

/// Taps of a linear-phase crossover. With the block of the filter bank its
/// delay is a whole number of ticks.
pub(super) const fn linear_taps(rate: Rate) -> usize {
    3072 * rate.fold() + 1
}
pub(super) const fn linear_late(rate: Rate) -> usize {
    (linear_taps(rate) - 1) / 2 + Bank::block(rate)
}

/// Fourth order crossover whose halves add up to an allpass.
#[derive(Clone, Copy, Default)]
struct Cross {
    low: [Cell; 2],
    high: [Cell; 2],
}
impl Cross {
    fn tune(&mut self, rate: Rate, hz: f64) {
        let q = std::f64::consts::FRAC_1_SQRT_2;
        self.low.iter_mut().for_each(|c| c.plain(rate, false, hz, q));
        self.high.iter_mut().for_each(|c| c.plain(rate, true, hz, q));
    }
    fn run(&mut self, ch: usize, x: f64) -> (f64, f64) {
        let [a, b] = &mut self.low;
        let [c, d] = &mut self.high;
        (b.run(ch, a.run(ch, x)), d.run(ch, c.run(ch, x)))
    }
}
enum Crossover {
    /// The crossovers, and allpasses that give every band the same phase.
    Minimum(Box<[Cross; 3]>, Box<[Cell; 3]>),
    Linear(Box<Bank>, Wait),
}
/// Crossover frequencies in order, at least a third of an octave apart.
pub fn crossings(p: &[f32]) -> [f32; 3] {
    let mut f = [p[3], p[4], p[5]];
    for i in 1..3 {
        f[i] = f[i].max(f[i - 1] * 1.26);
    }
    f
}
pub(super) struct Multi {
    bands: usize,
    split: Crossover,
    ride: [[Ride; 2]; SPLITS],
    rates: [Rates; SPLITS],
    /// Fades for solo and mute.
    open: [f32; SPLITS],
    tuned: [f32; 3],
    shown: [f32; SPLITS],
    fresh: bool,
}
impl Multi {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let bands = 3 + choice(p[1]).min(1);
        let split = if choice(p[2]) == 1 {
            let filters: Vec<Vec<f32>> = crossings(p)[..bands - 1]
                .iter()
                .map(|hz| {
                    let h = sinc(linear_taps(rate), *hz as f64 / rate.f64(), 70.);
                    h.into_iter().map(|x| x as f32).collect()
                })
                .collect();
            Crossover::Linear(Box::new(Bank::new(&filters, rate)), Wait::new(linear_late(rate)))
        } else {
            Crossover::Minimum(Default::default(), Default::default())
        };
        Self {
            bands,
            split,
            ride: Default::default(),
            rates: Default::default(),
            open: [1.; SPLITS],
            tuned: [0.; 3],
            shown: [0.; SPLITS],
            fresh: true,
        }
    }
}
impl Device for Multi {
    fn tick(&mut self, p: &[f32], t: &Tick) {
        for (b, r) in self.rates.iter_mut().enumerate() {
            let p = &p[FIRST + b * STEP..];
            *r = Rates::new(t.rate, 0, p[2], p[3]);
        }
        let f = crossings(p);
        if let (Crossover::Minimum(cross, turn), true) = (&mut self.split, f != self.tuned) {
            self.tuned = f;
            let q = std::f64::consts::FRAC_1_SQRT_2;
            for i in 0..3 {
                cross[i].tune(t.rate, f[i] as f64);
                turn[i].turn(t.rate, f[i] as f64, q);
            }
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let q = p.to;
        let n = self.bands;
        let state = |b: usize| choice(q[FIRST + b * STEP + 5]);
        let solo = (0..n).any(|b| state(b) == 1);
        let fade = if self.fresh { 1. } else { pole(p.rate, 5.) };
        self.fresh = false;
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let mut bands = [[0f32; 2]; SPLITS];
            match &mut self.split {
                Crossover::Minimum(cross, turn) => {
                    for ch in 0..2 {
                        let x = f[ch] as f64;
                        let out = if n == 3 {
                            let (low, rest) = cross[0].run(ch, x);
                            let (mid, high) = cross[1].run(ch, rest);
                            [turn[1].run(ch, low), mid, high, 0.]
                        } else {
                            let (low, high) = cross[1].run(ch, x);
                            let (a, b) = cross[0].run(ch, turn[2].run(ch, low));
                            let (c, d) = cross[2].run(ch, turn[0].run(ch, high));
                            [a, b, c, d]
                        };
                        for (b, y) in bands.iter_mut().zip(out) {
                            b[ch] = y as f32;
                        }
                    }
                }
                Crossover::Linear(bank, wait) => {
                    let mut low = [[0f32; 2]; SPLITS];
                    bank.run([f[0], f[1]], &mut low[..n - 1]);
                    let mut all = [f[0], f[1]];
                    wait.run(&mut all);
                    // Each band is what one low-pass has more than the last,
                    // so they add up to the input whatever the filters do.
                    low[n - 1] = all;
                    for b in 0..n {
                        for ch in 0..2 {
                            bands[b][ch] = low[b][ch] - if b > 0 { low[b - 1][ch] } else { 0. };
                        }
                    }
                }
            }
            let mix = p.get(0, i);
            let knee = p.get(6, i);
            let output = amp(p.get(8, i));
            let (mut dry, mut wet) = ([0f32; 2], [0f32; 2]);
            for b in 0..n {
                let at = FIRST + b * STEP;
                let x = bands[b];
                let own = x.map(|x| 20. * x.abs().max(1e-6).xlog10());
                let loudest = own[0].max(own[1]);
                let (threshold, ratio, gain) = (p.get(at, i), p.get(at + 1, i), p.get(at + 4, i));
                let heard = match state(b) {
                    1 => 1.,
                    2 => 0.,
                    _ if solo => 0.,
                    _ => 1.,
                };
                self.open[b] = flush(self.open[b] + (heard - self.open[b]) * fade);
                for ch in 0..2 {
                    let level = own[ch] + (loudest - own[ch]) * q[7];
                    let target = if state(b) == 3 {
                        0.
                    } else {
                        -over(level, threshold, knee) * (1. - 1. / ratio)
                    };
                    let now = self.ride[b][ch].to(target, &self.rates[b]);
                    let level = if state(b) == 3 { 1. } else { amp(now + gain) };
                    dry[ch] += x[ch];
                    wet[ch] += x[ch] * level * self.open[b];
                    self.shown[b] = self.shown[b].min(now);
                }
            }
            // Dry signal has been through the same crossovers, so blending
            // it in never combs.
            for ch in 0..2 {
                f[ch] = dry[ch] + (wet[ch] * output - dry[ch]) * mix;
            }
        }
        if let Crossover::Minimum(cross, turn) = &mut self.split {
            for c in cross.iter_mut() {
                c.low.iter_mut().chain(&mut c.high).for_each(Cell::rest);
            }
            turn.iter_mut().for_each(Cell::rest);
        }
    }
    fn show(&mut self, tap: &Tap) {
        for (b, shown) in self.shown.iter_mut().enumerate() {
            tap.level(b, *shown);
            *shown = self.ride[b][0].now;
        }
    }
}

// ------------------------------------------------------------------ limiter

/// Steps from one sample to the next, and the reach of the filter that finds
/// the values between, which delays the limiter by two ticks.
const BETWEEN: usize = 4;
const HALF: usize = 32;

/// Largest value of the reconstructed waveform around a sample.
struct Peaks {
    filters: [[f32; HALF * 2]; BETWEEN - 1],
    /// The short filters of a standard loudness meter, which reads extreme
    /// treble a little higher than it is. Its reading must hold as well.
    meter: [[f32; 16]; 4],
    past: [[f32; HALF * 4]; 2],
    at: usize,
    before: [f32; 2],
    /// The last two values found, sizes only.
    trail: [[f32; 2]; 2],
}
impl Peaks {
    fn new() -> Self {
        let mut filters = [[0.; HALF * 2]; BETWEEN - 1];
        for (n, h) in filters.iter_mut().enumerate() {
            let shift = (n + 1) as f64 / BETWEEN as f64;
            for (i, h) in h.iter_mut().enumerate() {
                // Distance from the point between samples HALF-1 and HALF.
                let t = i as f64 - (HALF - 1) as f64 - shift;
                let x = std::f64::consts::PI * t;
                let r = t / HALF as f64;
                let window = kit::bessel(3.5 * (1. - r * r).max(0.).sqrt()) / kit::bessel(3.5);
                *h = (x.xsin() / x * window) as f32;
            }
        }
        let mut meter = [[0.; 16]; 4];
        for n in 0..48 {
            let t = n as f64 - 23.5;
            let x = std::f64::consts::PI * t / 4.;
            let r = t / 23.5;
            let window = kit::bessel(7. * (1. - r * r).max(0.).sqrt()) / kit::bessel(7.);
            // Oldest first, after four places left empty.
            meter[n % 4][15 - n / 4] = (x.xsin() / x * window) as f32;
        }
        Self {
            filters,
            meter,
            past: [[0.; HALF * 4]; 2],
            at: 0,
            before: [0.; 2],
            trail: [[0.; 2]; 2],
        }
    }
    /// The peak around the sample `HALF` pushes ago.
    fn push(&mut self, x: [f32; 2]) -> [f32; 2] {
        const N: usize = HALF * 2;
        let i = self.at;
        self.at = (i + 1) % N;
        [0, 1].map(|ch| {
            self.past[ch][i] = x[ch];
            self.past[ch][i + N] = x[ch];
            let past = &self.past[ch][i + 1..i + 1 + N];
            let [a, b, c] = self.filters.each_ref().map(|h| dot(past, h).abs());
            let mut top = past[HALF - 1].abs();
            let [mut left, mut mid] = self.trail[ch];
            for right in [a, b, c, past[HALF].abs()] {
                if mid > left && mid >= right {
                    // The crest of a parabola through three values.
                    let bend = 2. * mid - left - right;
                    mid += (right - left).powi(2) / (8. * bend).max(1e-12);
                }
                top = top.max(mid).max(right);
                (left, mid) = (mid, right);
            }
            self.trail[ch] = [left, mid];
            let near = &past[HALF - 10..HALF + 6];
            for h in &self.meter {
                top = top.max(dot(near, h).abs());
            }
            // This interval and the one before it both touch the sample.
            let both = top.max(self.before[ch]);
            self.before[ch] = top;
            both
        })
    }
}

/// Lowest of the last `len` values.
pub(super) struct Lowest {
    queue: Box<[(f32, u64)]>,
    head: usize,
    count: usize,
    now: u64,
    len: u64,
}
impl Lowest {
    pub fn new(len: usize) -> Self {
        Self {
            queue: vec![(1., 0); len + 1].into(),
            head: 0,
            count: 0,
            now: 0,
            len: len as u64,
        }
    }
    pub fn push(&mut self, x: f32) -> f32 {
        let n = self.queue.len();
        while self.count > 0 && self.queue[(self.head + self.count - 1) % n].0 >= x {
            self.count -= 1;
        }
        self.queue[(self.head + self.count) % n] = (x, self.now);
        self.count += 1;
        if self.queue[self.head].1 + self.len <= self.now {
            self.head = (self.head + 1) % n;
            self.count -= 1;
        }
        self.now += 1;
        self.queue[self.head].0
    }
}
/// Running mean in whole numbers, so nothing builds up over hours.
pub(super) struct Mean {
    data: Box<[u64]>,
    at: usize,
    sum: u64,
}
impl Mean {
    const ONE: f64 = (1u64 << 40) as f64;
    pub fn new(len: usize) -> Self {
        let one = Self::ONE as u64;
        Self {
            data: vec![one; len].into(),
            at: 0,
            sum: one * len as u64,
        }
    }
    pub fn push(&mut self, x: f64) -> f64 {
        // Rounded down: the gain may be lower than asked, never higher.
        let x = (x * Self::ONE) as u64;
        self.sum = self.sum - self.data[self.at] + x;
        self.data[self.at] = x;
        self.at = (self.at + 1) % self.data.len();
        self.sum as f64 / (Self::ONE * self.data.len() as f64)
    }
}
struct Side {
    lowest: Lowest,
    means: [Mean; 2],
    /// Gain on its way back, and a slower one for dense material.
    back: f32,
    slow: f32,
}
pub(super) struct Limit {
    peaks: Peaks,
    wait: Wait,
    sides: [Side; 2],
    shown: f32,
}
impl Limit {
    pub fn new(p: &[f32], rate: Rate) -> Self {
        let ahead = ahead(rate, choice(p[5]).min(3) + 1);
        let side = || Side {
            // The gain is all the way down a few samples before a peak and
            // stays there a few after, as its neighbours shape it too.
            lowest: Lowest::new(ahead + 5),
            means: [Mean::new(ahead / 2 - 2), Mean::new(ahead / 2 - 2)],
            back: 1.,
            slow: 1.,
        };
        Self {
            peaks: Peaks::new(),
            wait: Wait::new(latency(Kind::TruePeak, p, rate)),
            sides: [side(), side()],
            shown: 1.,
        }
    }
}
/// Room for what a moving gain does between samples, and for rounding.
const MARGIN: f32 = 0.994;
impl Device for Limit {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let q = p.to;
        let shape = choice(q[3]);
        let pole = |ms: f32| pole(p.rate, ms);
        let release = pole(q[2] * [1., 0.3, 0.5][shape.min(2)]);
        let (late, sink) = (pole(q[2] * 8.), pole(60.));
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            let input = p.amp(1, i);
            f[0] *= input;
            f[1] *= input;
            let ceiling = p.amp(0, i);
            let peaks = self.peaks.push([f[0], f[1]]);
            let need = peaks.map(|x| (ceiling * MARGIN / x.max(1e-9)).min(1.));
            let both = need[0].min(need[1]);
            self.wait.run(f);
            for ch in 0..2 {
                let s = &mut self.sides[ch];
                let need = need[ch] + (both - need[ch]) * q[4];
                let low = s.lowest.push(need);
                let mut goal = low;
                if shape == 2 {
                    // Sustained limiting sinks a second gain that returns
                    // slowly, so only its surface moves with each peak.
                    let rate = if low < s.slow { sink } else { late };
                    s.slow += (low - s.slow) * rate;
                    goal = low.min(s.slow.max(low) + (1. - s.slow) * 0.5);
                }
                s.back = low.min(s.back + (goal - s.back) * release);
                let [a, b] = &mut s.means;
                let gain = b.push(a.push(s.back as f64)) as f32;
                self.shown = self.shown.min(gain);
                // The clamp only meets what lies between two numbers.
                f[ch] = (f[ch] * gain).clamp(-ceiling, ceiling);
            }
        }
    }
    fn show(&mut self, tap: &Tap) {
        tap.level(0, 20. * self.shown.max(1e-6).xlog10());
        self.shown = 1.;
    }
}
