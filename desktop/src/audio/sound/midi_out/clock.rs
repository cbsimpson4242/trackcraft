// SPDX-License-Identifier: GPL-3.0-or-later
//! A MIDI clock for one port, with a rate of its own, at a place in the chain.
//! The clock that the program sends as chosen on its Sync page comes before it
//! where both want one port.
use super::*;

/// Position of the offset.
pub const OFFSET_AT: usize = 2;
const TICKS: &[&str] = &["6", "12", "24", "48", "96"];
const RATES: [u32; 5] = [6, 12, 24, 48, 96];
static OFFSETS: Grid = Grid {
    coarse: 1.,
    fine: 0.1,
    digits: 1,
    suffix: "ms",
};
pub(in crate::audio::sound) const SPECS: &[Spec] = &[
    pick("Ticks", TICKS, 2),
    pick("Transport", OFF_ON, 1),
    lin("Offset", -100., 100., 0., Unit::Steps(&OFFSETS)).fixed(),
];
fn rate(p: &[f32]) -> u32 {
    RATES[kit::choice(p[0]).min(RATES.len() - 1)]
}
/// Sixteenths between two places where it may start. Each has a tick.
fn grid(rate: u32) -> u32 {
    if rate == 6 {
        2
    } else {
        1
    }
}
/// The ticks of one quarter note over time in seconds.
pub(in crate::audio::sound) fn drawn(p: &[f32], bpm: f64, points: usize) -> (Vec<f32>, f32) {
    let rate = rate(p) as f64;
    let seconds = 60. / bpm;
    let curve = (0..points).map(|i| {
        let x = i as f64 / points as f64 * rate;
        // With many of them, a tick is still thinner than what is between.
        if x.fract() < (rate / points as f64 * 1.5).clamp(0.1, 0.5) {
            1.
        } else {
            0.
        }
    });
    (curve.collect(), seconds as f32)
}

pub(in crate::audio::sound) struct MidiClock {
    wait: Wait,
    shift: i64,
    rate: u32,
    pace: Pace,
    carrier: Carrier,
    /// The next tick and its frame.
    number: i64,
    due: i64,
    out: Outbox,
}
impl MidiClock {
    pub fn new(m: &Module, own: Rate) -> Self {
        let rate = rate(&m.params);
        Self {
            wait: Wait::new(latency(&m.params, own)),
            shift: super::super::super::io::volts::frames(m.params[OFFSET_AT], own) as i64,
            rate,
            pace: plain((1, rate)),
            carrier: Carrier::new(grid(rate)),
            number: 0,
            due: i64::MAX,
            out: Outbox::new(),
        }
    }
}
impl Device for MidiClock {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        let rate = rate(p);
        if rate != self.rate {
            self.rate = rate;
            self.pace = plain((1, rate));
            self.carrier.grid = plain((grid(rate), 4));
            if let Some(frame) = self.carrier.expect {
                self.number = self.pace.next(&self.carrier.section, frame);
                self.due = self.pace.frame(&self.carrier.section, self.number);
            }
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        self.wait.run(buf);
        let frames = buf.len() / 2;
        let says = kit::on(p.to[1]);
        let mut i = 0;
        while i < frames {
            let song = cue.song(i);
            let n = (frames - i)
                .min(song.room.min(frames as u64) as usize)
                .max(1);
            let at = cue.due(i) + self.shift;
            if self.carrier.go(&song, n, at, says, &mut self.out) {
                self.number = self.pace.next(&self.carrier.section, song.frame);
                self.due = self.pace.frame(&self.carrier.section, self.number);
            }
            while self.due < song.frame + n as i64 {
                let ahead = self.due < self.carrier.open;
                // After an edit the receiver may still be running. Between a
                // jump and the place where it goes on it is told of no time.
                let loose = !song.begun || ahead && self.carrier.first;
                if !ahead || loose {
                    let at = at + self.due - song.frame;
                    self.out.put(at, rank::TICK, Why::Tick { loose }, &[0xf8]);
                }
                self.number += 1;
                self.due = self.pace.frame(&self.carrier.section, self.number);
            }
            i += n;
        }
    }
    fn letters(&mut self) -> Option<&mut Vec<Letter>> {
        Some(&mut self.out.0)
    }
}
