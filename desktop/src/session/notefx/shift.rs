// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes at another pitch: moved by steps, kept in a key, or changed by chance
//! together with everything else that a note has.
use super::{more::*, *};

pub(super) const TRANSPOSE: &[Spec] = &[
    pitch("Semitones", 48, 0),
    pitch("Octaves", 4, 0),
    spec("Cents", (-100, 100), 0, 1, Show::Signed),
    pitch("Key notes", 28, 0),
    choice("Into the key", OFF_ON),
];
pub(super) const SCALE: &[Spec] = &[
    choice("Root", &KEYS),
    choice("Scale", &SCALE_NAMES),
    choice("Other notes", &["Nearest", "Up", "Down", "Remove"]),
    choice(crate::lang::twice::TONALITY_FROM, FROM),
    pitch("Key notes", 28, 0),
    choice("Keep", &["Notes in key", "Other notes"]),
];
const WAYS: &[&str] = &["Both", "Up", "Down"];
pub(super) const RANDOM: &[Spec] = &[
    spec("Range", (0, 48), 12, 1, Show::Number),
    choice("Direction", WAYS),
    choice("Root", &KEYS),
    choice("Scale", &SCALE_NAMES),
    percent("Chance", (0, 100), 100),
    spec("Seed", (0, 999), 0, 1, Show::Number),
    choice(crate::lang::twice::TONALITY_FROM, FROM),
    spec("Velocity", (0, 126), 0, 2, Show::Number),
    choice("Velocity way", WAYS),
    percent("Velocity chance", (0, 100), 100),
    percent("Timbre", (0, 100), 0),
    choice("Timbre way", WAYS),
    percent("Timbre chance", (0, 100), 100),
    percent("Pressure", (0, 100), 0),
    choice("Pressure way", WAYS),
    percent("Pressure chance", (0, 100), 100),
    percent("Pan", (0, 100), 0),
    choice("Pan way", WAYS),
    percent("Pan chance", (0, 100), 100),
    spec("Gain", (0, 120), 0, 10, Show::Decibels),
    choice("Gain way", WAYS),
    percent("Gain chance", (0, 100), 100),
];
/// Where the settings of velocity, timbre, pressure, pan and gain begin.
const MORE: usize = 7;
pub(super) fn follows(d: &Device) -> bool {
    match d.kind {
        Kind::Transpose => d.get(3) != 0 || d.get(4) != 0,
        Kind::Scale => d.get(FOLLOW) != 0,
        _ => d.get(RANDOM_FOLLOW) != 0,
    }
}

pub(super) struct Shift {
    kind: Kind,
    v: [i16; RANDOM.len()],
    seed: u64,
}
impl Shift {
    pub fn new(m: &Make) -> Self {
        Self {
            kind: m.d.kind,
            v: std::array::from_fn(|i| m.d.get(i)),
            seed: match m.d.kind {
                Kind::Random => hash(m.seed, m.d.get(5) as u64),
                _ => 0,
            },
        }
    }
    fn transposed(&self, e: &mut Event, now: &Now) -> i32 {
        let v = &self.v;
        let mut key = e.key as i32 + v[0] as i32 + 12 * v[1] as i32;
        e.shade.cents = e.shade.cents.saturating_add(v[2]);
        if v[3] == 0 && v[4] == 0 {
            return key;
        }
        // Without a key in the project every note belongs.
        let Some(of) = now.key(e.at) else {
            return key + v[3] as i32;
        };
        key = of.step(key, v[3].into());
        match u8::try_from(key) {
            Ok(k @ 0..=127) if v[4] != 0 => of.snap(k, key::Pull::Nearest).into(),
            _ => key,
        }
    }
    fn in_key(&self, e: &Event, now: &Now) -> Option<i32> {
        let v = &self.v;
        let of = now.key(e.at);
        // Without a key in the project every note belongs.
        let inside = |k: i32| match v[FOLLOW] {
            0 => in_scale(k, v[0], v[1]),
            _ => of.is_none_or(|of| of.has(k)),
        };
        let key = e.key as i32;
        if v[5] != 0 {
            return Some(key).filter(|k| !inside(*k));
        }
        let fits = |k: &i32| (0..128).contains(k) && inside(*k);
        let found = match v[2] {
            0 => (0..12).flat_map(|d| [key - d, key + d]).find(fits),
            1 => (key..key + 12).find(fits),
            2 => (key - 11..=key).rev().find(fits),
            _ => Some(key).filter(fits),
        }?;
        let by = v[4] as i32;
        Some(match (by, v[FOLLOW]) {
            (0, _) => found,
            (_, 0) => key::Key::new(v[0] as u8, v[1] as u8).step(found, by),
            _ => of.map_or(found + by, |of| of.step(found, by)),
        })
    }
    /// A pitch that was drawn for a note, if it is one of those that change.
    fn drawn(&self, e: &Event, now: &Now, h: u64) -> Option<i32> {
        let v = &self.v;
        if below(hash(h, 1), 100) >= v[4] as u64 {
            return None;
        }
        let (key, range) = (e.key as i32, v[0] as i32);
        let low = (key - if v[1] == 1 { 0 } else { range }).max(0);
        let high = (key + if v[1] == 2 { 0 } else { range }).min(127);
        let of = now.key(e.at);
        let fits = |k: &i32| match v[RANDOM_FOLLOW] {
            0 => in_scale(*k, v[2], v[3]),
            _ => of.is_none_or(|of| of.has(*k)),
        };
        let count = (low..=high).filter(fits).count() as u64;
        let pick = below(h, count.max(1)) as usize;
        Some((low..=high).filter(fits).nth(pick).unwrap_or(key))
    }
    /// What else chance does to a note. The amounts are in the unit of what
    /// they move: steps of velocity, thousandths and hundredths of a decibel.
    fn touch(&self, e: &mut Event, h: u64) {
        const UNIT: [i32; 5] = [1, 10, 10, 10, 10];
        let mut by = [0i32; 5];
        for (i, by) in by.iter_mut().enumerate() {
            let at = MORE + 3 * i;
            let most = self.v[at] as i32 * UNIT[i];
            let h = hash(h, 100 + i as u64);
            if most == 0 || below(hash(h, 1), 100) >= self.v[at + 2] as u64 {
                continue;
            }
            *by = match self.v[at + 1] {
                0 => below(h, 2 * most as u64 + 1) as i32 - most,
                1 => below(h, most as u64 + 1) as i32,
                _ => -(below(h, most as u64 + 1) as i32),
            };
        }
        let [velocity, timbre, pressure, pan, gain] = by;
        if velocity != 0 {
            e.velocity = loud((e.velocity as i32 + velocity) as f32);
        }
        let s = &mut e.shade;
        let add = |x: &mut i16, by: i32, most: i32| {
            if by != 0 {
                *x = (*x as i32 + by).clamp(-most, most) as i16;
            }
        };
        add(&mut s.timbre, timbre, 1000);
        add(&mut s.pressure, pressure, 1000);
        add(&mut s.pan, pan, 1000);
        add(&mut s.gain, gain, 9600);
    }
}
impl Extra for Shift {
    fn take(&mut self, mut e: Event, now: &Now, out: &mut Vec<Event>) {
        if e.act != Act::On {
            return out.push(e);
        }
        let key = match self.kind {
            Kind::Transpose => self.transposed(&mut e, now),
            Kind::Scale => match self.in_key(&e, now) {
                Some(key) => key,
                None => return,
            },
            _ => {
                let h = hash(self.seed, e.id);
                let key = self.drawn(&e, now, h);
                self.touch(&mut e, h);
                key.unwrap_or(e.key as i32)
            }
        };
        if let Ok(key @ 0..=127) = u8::try_from(key) {
            out.push(Event { key, ..e });
        }
    }
    fn due(&self) -> Option<Time> {
        None
    }
    fn play(&mut self, _: Time, _: &Now, _: &mut Vec<Event>) {}
    fn idle(&self) -> bool {
        true
    }
    fn reset(&mut self) {}
    fn turn(&mut self, m: &Make) {
        *self = Self::new(m);
    }
}
