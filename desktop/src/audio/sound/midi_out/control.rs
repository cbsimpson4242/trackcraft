// SPDX-License-Identifier: GPL-3.0-or-later
//! Eight knobs that move settings of gear, each by its own kind of message.
use super::*;

pub const SLOTS: usize = 8;
/// Positions behind the knobs.
const CHANNEL: usize = SLOTS;
const RATE_AT: usize = SLOTS + 1;
const RESEND: usize = SLOTS + 2;
/// The first of the pairs that say what a knob sends.
pub const HEAD: usize = SLOTS + 3;
pub const EACH: usize = 2;
pub(in crate::audio::sound) const KINDS: &[&str] = &[
    "Nothing",
    "Controller",
    "14-bit pair",
    "Registered",
    "Unregistered",
    "Pitch bend",
    "Pressure",
];
static RATES: Grid = Grid {
    coarse: 10.,
    fine: 1.,
    digits: 0,
    suffix: "per s",
};
const fn knob(name: &'static str) -> Spec {
    lin(name, 0., 1., 0., Percent)
}
const fn number(name: &'static str, default: f32) -> Spec {
    count(name, 0., 16383., default)
}
pub(in crate::audio::sound) const SPECS: &[Spec] = &[
    knob("Knob 1"),
    knob("Knob 2"),
    knob("Knob 3"),
    knob("Knob 4"),
    knob("Knob 5"),
    knob("Knob 6"),
    knob("Knob 7"),
    knob("Knob 8"),
    count("Channel", 1., 16., 1.),
    lin("At most", 1., 1000., 100., Unit::Steps(&RATES)),
    pick("Resend", OFF_ON, 1),
    pick("1 Sends", KINDS, 1),
    number("1 Number", 74.),
    pick("2 Sends", KINDS, 0),
    number("2 Number", 71.),
    pick("3 Sends", KINDS, 0),
    number("3 Number", 73.),
    pick("4 Sends", KINDS, 0),
    number("4 Number", 72.),
    pick("5 Sends", KINDS, 0),
    number("5 Number", 91.),
    pick("6 Sends", KINDS, 0),
    number("6 Number", 93.),
    pick("7 Sends", KINDS, 0),
    number("7 Number", 5.),
    pick("8 Sends", KINDS, 0),
    number("8 Number", 1.),
];
/// The last controller of a channel. Those above it are for the modes of the
/// receiver, not for its sound.
pub const CONTROLLERS: u16 = 119;
/// The last pair. The upper half of a pair has a number of its own.
pub const PAIRS: u16 = 31;
/// What a slot is set to, and the highest number that this can have.
fn sort(p: &[f32], slot: usize) -> (usize, u16) {
    let kind = kit::choice(p[HEAD + slot * EACH]);
    let most = match kind {
        1 => CONTROLLERS,
        2 => PAIRS,
        3 | 4 => 16_383,
        _ => 0,
    };
    (kind, most)
}
/// Settings that make no difference as the others stand.
pub(in crate::audio::sound) fn idle(p: &[f32], n: usize) -> bool {
    match n {
        0..SLOTS => sort(p, n).0 == 0,
        n if n >= HEAD && (n - HEAD) % EACH == 1 => sort(p, (n - HEAD) / EACH).1 == 0,
        _ => false,
    }
}
/// Where the knobs stand that send anything.
pub(in crate::audio::sound) fn drawn(p: &[f32]) -> Vec<Option<f32>> {
    let used = |slot: usize| (sort(p, slot).0 > 0).then_some(p[slot]);
    (0..SLOTS).map(used).collect()
}
/// The knobs in use, or the first one, for a card.
pub(in crate::audio::sound) fn telling(p: &[f32]) -> Vec<usize> {
    let used = (0..SLOTS).filter(|slot| sort(p, *slot).0 > 0);
    let all: Vec<usize> = used.collect();
    if all.is_empty() {
        vec![0]
    } else {
        all
    }
}
/// The message for a knob that stands at `x`. None if it sends nothing.
pub(super) fn message(p: &[f32], slot: usize, x: f32) -> Option<Bytes> {
    let (kind, most) = sort(p, slot);
    let channel = (p[CHANNEL].round() as u8).clamp(1, 16) - 1;
    let number = (p[HEAD + slot * EACH + 1].round().max(0.) as u16).min(most);
    let x = x.clamp(0., 1.);
    let coarse = (x * 127.).round() as u8;
    let whole = (x * 16_383.).round() as u16;
    let (high, low) = ((whole >> 7) as u8, (whole & 127) as u8);
    let status = 0xb0 | channel;
    let n = number as u8 & 127;
    let long = |first: u8| {
        // Which of them it is, then where it stands.
        Bytes::of(&[
            status,
            first,
            (number >> 7) as u8,
            status,
            first - 1,
            n,
            status,
            6,
            high,
            status,
            38,
            low,
        ])
    };
    Some(match kind {
        1 => Bytes::of(&[status, n, coarse]),
        2 => Bytes::of(&[status, n, high, status, n + 32, low]),
        3 => long(101),
        4 => long(99),
        5 => Bytes::of(&[0xe0 | channel, low, high]),
        6 => Bytes::of(&[0xd0 | channel, coarse]),
        _ => return None,
    })
}

pub(in crate::audio::sound) struct Control {
    told: [Told; SLOTS],
    out: Outbox,
}
impl Control {
    pub fn new() -> Self {
        Self {
            told: Default::default(),
            out: Outbox::new(),
        }
    }
}
impl Device for Control {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, _: &mut [f32], cue: &Cue) {
        if !cue.song(0).begun {
            return;
        }
        let at = cue.due(0);
        let apart = (p.rate.f32() / p.to[RATE_AT].max(1.)).round() as i64;
        let when = (kit::on(p.to[RESEND]), true);
        for (slot, told) in self.told.iter_mut().enumerate() {
            // Where it is at the end of the tick, so that a step is told whole.
            let Some(now) = message(p.to, slot, p.to[slot]) else {
                continue;
            };
            let place = (rank::CONTROL, slot as u8);
            told.tell(&mut self.out, at, place, now, when, (p.rate, apart));
        }
    }
    fn letters(&mut self) -> Option<&mut Vec<Letter>> {
        Some(&mut self.out.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(all: &[(&str, f32)]) -> Vec<f32> {
        let mut p: Vec<f32> = SPECS.iter().map(|s| s.default).collect();
        for (name, v) in all {
            p[SPECS.iter().position(|s| s.name == *name).unwrap()] = *v;
        }
        p
    }
    #[test]
    fn every_kind_of_message_has_its_bytes() {
        let say = |kind: f32, number: f32, x: f32| {
            let p = set(&[("Channel", 3.), ("2 Sends", kind), ("2 Number", number)]);
            message(&p, 1, x).map(|b| b.get().to_vec())
        };
        assert_eq!(say(0., 7., 0.5), None);
        assert_eq!(say(1., 7., 1.).unwrap(), [0xb2, 7, 127]);
        // A number that this kind cannot have becomes the highest one.
        assert_eq!(say(1., 500., 0.5).unwrap(), [0xb2, 119, 64]);
        assert_eq!(say(2., 7., 1.).unwrap(), [0xb2, 7, 127, 0xb2, 39, 127]);
        let long = [0xb2, 101, 2, 0xb2, 100, 44, 0xb2, 6, 64, 0xb2, 38, 0];
        assert_eq!(say(3., 300., 0.5).unwrap(), long);
        let long = [0xb2, 99, 127, 0xb2, 98, 127, 0xb2, 6, 0, 0xb2, 38, 0];
        assert_eq!(say(4., 16_383., 0.).unwrap(), long);
        // The middle of the knob is no bend at all.
        assert_eq!(say(5., 7., 0.5).unwrap(), [0xe2, 0, 64]);
        assert_eq!(say(6., 7., 0.25).unwrap(), [0xd2, 32]);
    }
}
