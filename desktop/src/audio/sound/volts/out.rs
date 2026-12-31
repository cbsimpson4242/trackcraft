// SPDX-License-Identifier: GPL-3.0-or-later
//! One knob as a voltage. What moves the knob moves the gear.
use super::*;

const RANGES: &[&str] = &["0 to +", "- to +"];
pub(in crate::audio::sound) const SPECS: &[Spec] = &[
    lin("Value", 0., 1., 0., Percent),
    lin("Range", 0., 1., 0.5, Percent),
    pick("Goes", RANGES, 0),
    lin("Offset", -1., 1., 0., Percent),
    outlet("Volts to"),
    log("Smooth", 0.1, 5000., 0.1, Ms),
];
/// The voltage for some settings, as a share of the full range.
pub(in crate::audio::sound) fn level(value: f32, range: f32, goes: f32, offset: f32) -> f32 {
    let x = match kit::choice(goes) {
        1 => value * 2. - 1.,
        _ => value,
    };
    (x * range + offset).clamp(-1., 1.)
}
pub(in crate::audio::sound) fn drawn(p: &[f32], points: usize) -> Vec<f32> {
    let one = |i: usize| level(i as f32 / (points - 1) as f32, p[1], p[2], p[3]);
    (0..points).map(one).collect()
}

pub(in crate::audio::sound) struct Out {
    line: Line,
    now: Option<f64>,
}
impl Out {
    pub fn new() -> Self {
        Self {
            line: Line::default(),
            now: None,
        }
    }
}
impl Device for Out {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], _: &Cue) {
        let Some((hub, at, first)) = self.line.open(buf.len() / 2) else {
            return;
        };
        if first && self.line.takes_over {
            self.now = Some(f64::from_bits(hub.left(0)));
        }
        // The shortest time is none at all, also where it was rounded.
        let ms = p.to[5] as f64;
        let rate = if ms < 0.105 { 1. } else { kit::pole64(p.rate, ms) };
        for i in 0..buf.len() / 2 {
            let x = level(p.get(0, i), p.get(1, i), p.to[2], p.get(3, i)) as f64;
            let now = self.now.get_or_insert(x);
            *now = if rate == 1. {
                x
            } else {
                *now + (x - *now) * rate
            };
            hub.send(0, at + i as u64, *now as f32);
        }
        hub.leave(0, self.now.unwrap_or(0.).to_bits());
        self.line.close(&hub, buf.len() / 2);
    }
    fn wire(&mut self, hub: &Arc<Hub>) {
        self.line.plug(hub);
    }
}
