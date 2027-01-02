// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of note effects that move while the notes play.
//!
//! An effect looks at a moving setting whenever it has something to do, and at
//! no other time. What it does therefore depends on the song alone and not on
//! how time is divided. Notes that were taken in keep what they were given:
//! an echo comes back as late for the release as it did for the attack.
//!
//! Curves are known for any frame. Modulators of a track are worked out after
//! its notes, so they are heard a fixed time late, and an effect that looks
//! ahead hears them later by that much. See `Line::aim_since`.
use super::*;

/// Where the settings of the steps begin among the addresses of a device, and
/// how many each has.
pub const PATTERN: u16 = 256;
pub const FIELDS: usize = 4;
/// Whether steps are skipped, one address for each, behind all of these.
pub const SKIP: u16 = 512;
const SKIPPED: Spec = choice("skipped", OFF_ON);
const FIELD: [Spec; FIELDS] = [
    percent("velocity", (0, 200), 100),
    percent("gate", (5, 200), 100),
    spec("pitch", (-24, 24), 0, 1, Show::Signed),
    percent("chance", (0, 100), 100),
];

// What the parts of a step, a stroke and a row are called.
const _: [&str; 11] = crate::texts![
    "way", "strings", "speed", "velocity", "gate", "pitch", "chance", "skipped", "on", "repeats", "tie",
];
const _: [&str; 10] = crate::texts![
    "Row {n} mute", "Row {n} plays", "Row {n} key", "Row {n} moved by", "Row {n} steps", "Row {n} rate",
    "Row {n} direction", "Row {n} swing", "Row {n} seed", "Row {n} channel",
];

/// What moves in a device: one of its settings, a part of a step of its
/// pattern, or a setting of a module of its patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    Setting(u16),
    Node(u16, u8),
}
/// A moving setting, by the place of its device in the chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dial {
    pub device: usize,
    pub what: What,
}
/// Where a dial stands, from 0 to 1: by its place among all, and a frame on
/// the clock that a pass is asked on.
pub type Look<'a> = &'a dyn Fn(usize, u64) -> f32;

impl Spec {
    /// Where a value is within the range.
    pub fn norm(&self, plain: f32) -> f32 {
        let (low, high) = (self.min as f32, self.max as f32);
        ((plain - low) / (high - low)).clamp(0., 1.)
    }
    pub fn land(&self, norm: f32) -> i16 {
        let (low, high) = (self.min as f32, self.max as f32);
        let v = low + (high - low) * norm.clamp(0., 1.);
        v.round() as i16
    }
    pub fn steps(&self) -> u32 {
        (self.max as i32 - self.min as i32) as u32
    }
}
impl Device {
    /// The setting an address names, and which step it belongs to.
    pub fn setting(&self, param: u16) -> Option<(&'static Spec, Option<usize>)> {
        let Some(k) = param.checked_sub(PATTERN) else {
            return Some((self.kind.specs().get(param as usize)?, None));
        };
        if let Some((_, step, field)) = rows::named(param) {
            let known = self.kind == Kind::Rows;
            return known.then_some((&rows::CELL[field], Some(step)));
        }
        if let Some((stroke, field)) = strokes::named(param) {
            let known = self.kind == Kind::Strum;
            return known.then_some((&strokes::STROKE[field], Some(stroke)));
        }
        if let Some(step) = param.checked_sub(SKIP) {
            let known = self.kind == Kind::Arpeggiator && usize::from(step) < STEPS;
            return known.then_some((&SKIPPED, Some(step.into())));
        }
        let (step, field) = (k as usize / FIELDS, k as usize % FIELDS);
        // Only the step player leaves notes out by chance.
        let known = step < self.kind.pattern() && (field < 3 || self.kind == Kind::StepPlayer);
        known.then(|| (&FIELD[field], Some(step)))
    }
    pub fn setting_name(&self, param: u16) -> Option<String> {
        let (spec, step) = self.setting(param)?;
        if let Some((row, step, _)) = rows::named(param) {
            return Some(told!("Row {row} step {step} {name}", row = row + 1, step = step + 1, name = spec.name));
        }
        if let Some((stroke, _)) = strokes::named(param) {
            return Some(told!("Stroke {stroke} {name}", stroke = stroke + 1, name = spec.name));
        }
        Some(match step {
            Some(n) => told!("Step {number} {name}", number = n + 1, name = spec.name),
            None => say(spec.name).into(),
        })
    }
    /// Every address, in order.
    pub fn settings(&self) -> impl Iterator<Item = u16> + '_ {
        let own = 0..self.kind.specs().len() as u16;
        let steps = PATTERN..PATTERN + (self.kind.pattern() * FIELDS) as u16;
        let all = own.chain(steps).chain(SKIP..SKIP + STEPS as u16);
        // As many steps as each row has now.
        let rows = 0..if self.kind == Kind::Rows { rows::ROWS } else { 0 };
        let cells = rows.flat_map(|r| (0..self.row_steps(r)).map(move |s| (r, s)));
        let cells =
            cells.flat_map(|(r, s)| (0..rows::CELL.len()).map(move |f| rows::address(r, s, f)));
        let strokes = 0..match self.kind {
            Kind::Strum if self.get(strokes::strum::PATTERN) != 0 => self.stroke_count(),
            _ => 0,
        };
        let strokes = strokes
            .flat_map(|s| (0..strokes::STROKE.len()).map(move |f| strokes::address(s, f)));
        let all = all.chain(cells).chain(strokes);
        all.filter(|p| self.setting(*p).is_some())
    }
    pub fn at(&self, param: u16) -> Option<i16> {
        let (_, step) = self.setting(param)?;
        let Some(n) = step else {
            return Some(self.get(param as usize));
        };
        if let Some((row, step, field)) = rows::named(param) {
            return Some(self.cell(row, step).get(field));
        }
        if let Some((stroke, field)) = strokes::named(param) {
            return Some(self.stroke(stroke).get(field));
        }
        let s = self.step(n);
        if param >= SKIP {
            return Some(s.skip.into());
        }
        Some(match (param - PATTERN) as usize % FIELDS {
            0 => s.velocity.into(),
            1 => s.gate.into(),
            2 => s.pitch.into(),
            _ => s.chance.into(),
        })
    }
    /// Change one setting, within its range.
    pub fn put(&mut self, param: u16, value: i16) {
        let Some((spec, step)) = self.setting(param) else {
            return;
        };
        let value = value.clamp(spec.min, spec.max);
        let Some(n) = step else {
            // Missing ones keep their default.
            while self.values.len() <= param as usize {
                self.values.push(self.get(self.values.len()));
            }
            self.values[param as usize] = value;
            return;
        };
        if let Some((row, step, field)) = rows::named(param) {
            return self.cell_mut(row, step).set(field, value);
        }
        if let Some((stroke, field)) = strokes::named(param) {
            return self.stroke_mut(stroke).set(field, value);
        }
        let s = &mut self.pattern()[n];
        if param >= SKIP {
            s.skip = value != 0;
            return;
        }
        match (param - PATTERN) as usize % FIELDS {
            0 => s.velocity = value as u8,
            1 => s.gate = value as u8,
            2 => s.pitch = value as i8,
            _ => s.chance = value as u8,
        }
    }
    /// The effect is built from this setting: it says which track is listened
    /// to, and what that track holds is worked out before anything plays.
    pub fn settled(&self, param: u16) -> bool {
        match self.kind {
            Kind::ChordFit => param == 0 || param as usize == chords::TRACK,
            Kind::Receiver => param as usize <= receive::FROM,
            _ => false,
        }
    }
    /// The device as it is at the ends of what moves in it: what holds for all
    /// of these holds on the way, too. Beside the device as it stands.
    fn ends(&self, moving: &[u16]) -> Vec<Self> {
        let known = |p: &u16| self.setting(*p).is_some_and(|s| s.1.is_none());
        let moving: Vec<u16> = moving.iter().copied().filter(known).collect();
        let mut out = vec![self.clone()];
        if moving.is_empty() {
            return out;
        }
        for high in [false, true] {
            let mut d = self.clone();
            for &p in &moving {
                let spec = &self.kind.specs()[p as usize];
                d.put(p, if high { spec.max } else { spec.min });
            }
            out.push(d);
        }
        out
    }
    /// The largest of something that a device says about itself, over all its
    /// moving settings can be. Each of them is taken to its best in turn, from
    /// several places.
    pub(super) fn most<T: PartialOrd + Copy>(&self, moving: &[u16], f: impl Fn(&Self) -> T) -> T {
        let mut best = f(self);
        if moving.is_empty() {
            return best;
        }
        for mut d in self.ends(moving) {
            for _ in 0..3 {
                for &p in moving {
                    let Some((spec, None)) = self.setting(p) else {
                        continue;
                    };
                    let tries = match spec.steps() {
                        0..=24 => (spec.min..=spec.max).collect(),
                        _ => vec![spec.min, spec.max],
                    };
                    let own = d.get(p as usize);
                    let (mut top, mut at) = (f(&d), own);
                    for v in tries {
                        d.put(p, v);
                        let now = f(&d);
                        if now > top {
                            (top, at) = (now, v);
                        }
                    }
                    d.put(p, at);
                    if top > best {
                        best = top;
                    }
                }
            }
        }
        best
    }
}

/// The moving settings of a chain, in the order they are looked up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moving(pub Vec<Dial>);
impl Moving {
    /// Those of one device, as addresses.
    pub(super) fn of(&self, device: usize) -> Vec<u16> {
        let own = self.0.iter().filter(|d| d.device == device);
        own.filter_map(|d| match d.what {
            What::Setting(p) => Some(p),
            What::Node(..) => None,
        })
        .collect()
    }
}
impl Chain {
    /// How long notes are held back at most while settings move, at 120 BPM.
    #[cfg(test)]
    pub(crate) fn wait_with(&self, moving: &Moving) -> Time {
        self.wait_at(0, moving, unit(120.into()))
    }
    /// The same at a tempo of its own, up to which a millisecond takes no more
    /// than `unit`.
    pub(crate) fn wait_until(&self, moving: &Moving, fastest: Bpm) -> Time {
        self.wait_at(0, moving, unit(fastest))
    }
    /// The same for a chain in another device, whose first one has this place.
    pub(super) fn wait_at(&self, first: usize, moving: &Moving, unit: f64) -> Time {
        let on = self.placed(first).filter(|(_, d)| d.plays());
        on.map(|(i, d)| nest::wait(d, i, moving, unit)).sum()
    }
    /// Whether a device takes the key of the project, or may come to do so.
    pub(super) fn follows_with(&self, moving: &Moving) -> bool {
        let all = self.all();
        let mut on = all.iter().enumerate().filter(|(_, d)| d.plays());
        on.any(|(i, d)| d.most(&moving.of(i), |d| d.follows() as u8) > 0)
    }
    pub(super) fn tail_with(&self, moving: &Moving, longest: Time, unit: f64) -> Time {
        self.tail_at(0, moving, longest, unit)
    }
    fn tail_at(&self, first: usize, moving: &Moving, longest: Time, unit: f64) -> Time {
        let mut tail = 0;
        for (i, d) in self.placed(first).filter(|(_, d)| d.plays()) {
            if d.kind.holds() {
                let had = longest + tail;
                tail += nest::longest(d, i, &|c, i| c.tail_at(i, moving, had, unit));
                continue;
            }
            let own = moving.of(i);
            tail += d.most(&own, |d| match d.kind {
                Kind::Reflect if !own.is_empty() => hits::bound(d, unit),
                _ => d.tail(longest + tail, unit),
            });
        }
        tail
    }
}

/// Reads the dials of a chain at a time of the engine.
pub(super) type Reading<'a> = &'a dyn Fn(usize, Time) -> f32;
/// Dials of one running device, with their places among all.
pub(super) struct Dials {
    pub device: Device,
    pub all: Vec<(usize, u16)>,
}
impl Dials {
    pub fn new(d: &Device, at: usize, moving: &Moving) -> Option<Box<Self>> {
        let own = moving.0.iter().enumerate();
        let all: Vec<_> = own
            .filter(|(_, x)| x.device == at)
            .filter_map(|(k, x)| match x.what {
                What::Setting(p) => d.setting(p).filter(|_| !d.settled(p)).map(|_| (k, p)),
                What::Node(..) => None,
            })
            .collect();
        if all.is_empty() {
            return None;
        }
        let mut device = d.clone();
        // Room for every setting, so that turning one takes no memory.
        device.pattern();
        if d.kind == Kind::Rows {
            device.fill_rows();
        }
        if d.kind == Kind::Strum {
            device.stroke_mut(strokes::MOST - 1);
        }
        while device.values.len() < d.kind.specs().len() {
            device.values.push(device.get(device.values.len()));
        }
        Some(Box::new(Self { device, all }))
    }
    /// Look at all of them. True if any has another value than before.
    pub fn look(&mut self, at: Time, turn: Reading) -> bool {
        let mut news = false;
        for &(k, param) in &self.all {
            let Some((spec, _)) = self.device.setting(param) else {
                continue;
            };
            let v = spec.land(turn(k, at));
            if self.device.at(param) != Some(v) {
                self.device.put(param, v);
                news = true;
            }
        }
        news
    }
}
