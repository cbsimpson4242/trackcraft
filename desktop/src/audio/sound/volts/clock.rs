// SPDX-License-Identifier: GPL-3.0-or-later
//! A clock for gear: a pulse on one channel, a gate that is high while the song
//! runs on another, and a pulse that sets a sequencer back on a third.
use super::{pulses::Pace, *};

/// Position of the offset.
pub const OFFSET_AT: usize = 11;
const COUNTS: &[&str] = &["Pulses", "Note value"];
const NOTES: &[&str] = &[
    "1/1", "1/2", "1/2T", "1/4.", "1/4", "1/4T", "1/8.", "1/8", "1/8T", "1/16.", "1/16", "1/16T",
    "1/32", "1/32T", "1/64",
];
/// The same in quarter notes.
const STEPS: [(u32, u32); 15] = [
    (4, 1),
    (2, 1),
    (4, 3),
    (3, 2),
    (1, 1),
    (2, 3),
    (3, 4),
    (1, 2),
    (1, 3),
    (3, 8),
    (1, 4),
    (1, 6),
    (1, 8),
    (1, 12),
    (1, 16),
];
const PAIRS: &[&str] = &["1/8", "1/16"];
const RESETS: &[&str] = &["Start", "Start, jumps"];
static RATES: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "per 1/4",
};
pub(in crate::audio::sound) const SPECS: &[Spec] = &[
    pick("Rate by", COUNTS, 0),
    lin("Pulses", 1., 48., 4., Unit::Steps(&RATES)),
    pick("Note", NOTES, 10),
    log("Length", 0.5, 100., 5., Ms),
    lin("Level", -1., 1., 0.5, Percent),
    lin("Swing", 0.5, 0.75, 0.5, Percent),
    pick("Swing by", PAIRS, 1),
    pick("Reset at", RESETS, 0),
    outlet("Clock to"),
    outlet("Run to"),
    outlet("Reset to"),
    OFFSET,
];
/// Shortest time between two pulses that would run into each other, in frames
/// at the rate of files.
const GAP: usize = 24;

/// What the settings ask for.
pub fn pace(p: &[f32]) -> Pace {
    let step = match kit::choice(p[0]) {
        0 => (1, p[1].round().clamp(1., 48.) as u32),
        _ => STEPS[kit::choice(p[2]).min(STEPS.len() - 1)],
    };
    Pace {
        step,
        swing: p[5] as f64,
        half: [0.5, 0.25][kit::choice(p[6]).min(1)],
    }
}

/// Settings that make no difference as the others stand.
pub(in crate::audio::sound) fn idle(p: &[f32], n: usize) -> bool {
    match n {
        1 => kit::choice(p[0]) == 1,
        2 => kit::choice(p[0]) == 0,
        6 => p[5] == 0.5,
        7 => p[10] == 0.,
        _ => false,
    }
}
/// The pulses of two quarter notes, or of two pulses if they are longer, over
/// time in seconds.
pub(in crate::audio::sound) fn drawn(p: &[f32], bpm: f64, points: usize) -> (Vec<f32>, f32) {
    let pace = pace(p);
    let section = Section {
        bpm: bpm.into(),
        to: bpm.into(),
        ..Section::START
    };
    let quarters = 2f64.max(pace.step.0 as f64 / pace.step.1 as f64 * 2.);
    let frames = section.frame_at(quarters);
    let rate = section.rate.f64();
    let length = p[3] as f64 * rate / 1000.;
    // A pulse that is thinner than a point still has to be seen.
    let thin = frames / points as f64 * 1.5;
    let curve = (0..points).map(|i| {
        let at = frames * i as f64 / points as f64;
        let n = pace.next(&section, at as i64 + 1) - 1;
        let from = pace.frame(&section, n) as f64;
        let apart = pace.frame(&section, n + 1) as f64 - from;
        let high = at - from < length.min(apart * 0.75).max(thin.min(apart * 0.5));
        if high {
            p[4]
        } else {
            0.
        }
    });
    (curve.collect(), (frames / rate) as f32)
}

/// One output that goes high for some frames.
#[derive(Clone, Copy, Default)]
struct Pulse {
    /// Frames until it goes high, and frames it is high from then on.
    wait: i64,
    left: i64,
}
impl Pulse {
    fn fire(&mut self, width: i64, gap: i64) {
        // A new one has to be seen as one.
        self.wait = if self.left > 0 { gap.min(width) } else { 0 };
        self.left = width;
    }
    fn next(&mut self) -> bool {
        if self.wait > 0 {
            self.wait -= 1;
            return false;
        }
        let on = self.left > 0;
        self.left -= i64::from(on);
        on
    }
}
pub(in crate::audio::sound) struct Clock {
    line: Line,
    wait: Wait,
    pace: Pace,
    /// The section, the next pulse and its frame, and the frame that follows.
    section: Section,
    number: i64,
    due: i64,
    expect: Option<i64>,
    pulse: Pulse,
    reset: Pulse,
    /// The level of the clock now, for the picture.
    high: bool,
}
impl Clock {
    pub fn new(m: &Module, rate: Rate) -> Self {
        Self {
            line: Line::default(),
            wait: Wait::new(latency(m.kind, &m.params, rate)),
            pace: pace(&m.params),
            section: Section::default(),
            number: 0,
            due: i64::MAX,
            expect: None,
            pulse: Pulse::default(),
            reset: Pulse::default(),
            high: false,
        }
    }
}
impl Device for Clock {
    fn tick(&mut self, p: &[f32], _: &Tick) {
        let pace = pace(p);
        if pace != self.pace {
            self.pace = pace;
            // Looked up again, but never the pulse that has just been.
            if let Some(frame) = self.expect {
                self.number = pace.next(&self.section, frame);
                self.due = pace.frame(&self.section, self.number);
            }
        }
    }
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        self.wait.run(buf);
        let frames = buf.len() / 2;
        let Some((hub, at, first)) = self.line.open(frames) else {
            return;
        };
        if first && self.line.takes_over {
            let half = |n: usize| {
                let x = hub.left(n);
                Pulse {
                    wait: (x >> 32) as i64,
                    left: (x & 0xffff_ffff) as i64,
                }
            };
            (self.pulse, self.reset) = (half(0), half(1));
        }
        let gap = p.rate.of(GAP) as i64;
        let length = (p.to[3] as f64 * p.rate.f64() / 1000.).round().max(1.) as i64;
        let mut i = 0;
        while i < frames {
            let song = cue.song(i);
            let n = (frames - i)
                .min(song.room.min(frames as u64) as usize)
                .max(1);
            if !song.begun && !self.line.takes_over {
                // Nothing of the song has come here yet.
                i += n;
                continue;
            }
            let jumped = self.expect != Some(song.frame);
            if jumped {
                self.number = self.pace.next(song.section, song.frame);
                let start = self.expect.is_none();
                if !(start && self.line.takes_over) && (start || kit::on(p.to[7])) {
                    self.reset.fire(length, gap);
                }
            }
            if jumped || self.section != *song.section {
                self.section = *song.section;
                self.due = self.pace.frame(&self.section, self.number);
            }
            for k in 0..n {
                let frame = song.frame + k as i64;
                if frame >= self.due {
                    self.number += 1;
                    self.due = self.pace.frame(&self.section, self.number);
                    let apart = self.due - frame;
                    self.pulse.fire(length.min(apart * 3 / 4).max(1), gap);
                }
                let level = p.get(4, i + k);
                self.high = self.pulse.next();
                let reset = self.reset.next();
                for (slot, on) in [self.high, true, reset].into_iter().enumerate() {
                    hub.send(slot, at + (i + k) as u64, if on { level } else { 0. });
                }
            }
            self.expect = Some(song.frame + n as i64);
            i += n;
        }
        let whole = |x: &Pulse| (x.wait as u64) << 32 | x.left as u64;
        hub.leave(0, whole(&self.pulse));
        hub.leave(1, whole(&self.reset));
        self.line.close(&hub, frames);
    }
    fn wire(&mut self, hub: &Arc<Hub>) {
        self.line.plug(hub);
    }
}
