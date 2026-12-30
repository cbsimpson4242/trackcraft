// SPDX-License-Identifier: GPL-3.0-or-later
//! A click on every beat, over what is played. It is added after the master
//! and only on the way to a device, so no export, stem or take has it.
use super::*;
use crate::audio::exact::Exact;

/// Length of one click, and its two pitches.
const LEN: u64 = RATE as u64 / 25;
const HIGH: f64 = 1_760.;
const LOW: f64 = 1_174.7;

pub(super) struct Click {
    pub on: bool,
    sections: Arc<[session::Section]>,
    lap: Option<session::launcher::Lap>,
}
impl Click {
    pub fn new(s: &Session, cycle: bool) -> Self {
        let (from, to) = s.cycle_range();
        Self {
            on: false,
            sections: s.sections().into(),
            lap: (cycle && from < to).then_some(session::launcher::Lap { from, to }),
        }
    }
    /// Frames since the last beat of the meter, where the ruler has it, and
    /// whether that was the first of a bar.
    fn beat(&self, frame: u64) -> (u64, bool) {
        let (_, beat, since) = tempo::at(&self.sections, frame).count(frame);
        (since, beat == 0)
    }
    /// The beats before frame `start`, with `left` frames to go. Always heard.
    pub fn count(&self, start: u64, left: u64, out: &mut [Frame]) -> usize {
        let n = (out.len() as u64).min(left) as usize;
        let frame = self.lap.map_or(start, |lap| lap.timeline(start));
        // At the tempo and in the meter that it leads up to.
        let s = tempo::at(&self.sections, frame);
        let length = RATE as f64 * 60. / s.speed(frame as f64) * s.unit();
        for (i, y) in out[..n].iter_mut().enumerate() {
            let left = left - i as u64;
            // Whole beats to go, and the frames since the last of them.
            let beats = (left as f64 / length - 1e-9).ceil();
            let since = ((beats * length).round() as u64).saturating_sub(left);
            let first = (beats as u64).is_multiple_of(s.meter.max(1) as u64);
            *y = [Self::sound(since, first); 2];
        }
        n
    }
    fn sound(since: u64, first: bool) -> f32 {
        if since >= LEN {
            return 0.;
        }
        let t = since as f64 / RATE as f64;
        let hertz = if first { HIGH } else { LOW };
        let fade = (1. - since as f64 / LEN as f64).powi(2);
        let level = if first { 0.35 } else { 0.22 };
        ((t * hertz * std::f64::consts::TAU).xsin() * fade * level) as f32
    }
    /// `at` is the performance frame of the first one.
    pub fn add(&self, at: u64, out: &mut [Frame]) {
        if !self.on {
            return;
        }
        // Where the last click began, for as long as nothing else can come.
        let (mut since, mut first, mut until) = (0, false, 0);
        for (i, y) in out.iter_mut().enumerate() {
            let at = at + i as u64;
            if at >= until {
                let frame = self.lap.map_or(at, |lap| lap.timeline(at));
                (since, first) = self.beat(frame);
                let next = tempo::next_line(&self.sections, frame, session::Section::unit);
                let end = self.lap.map_or(next, |lap| match frame < lap.to {
                    true => next.min(lap.to),
                    false => next,
                });
                until = at + (end - frame);
            } else {
                since += 1;
            }
            let x = Self::sound(since, first);
            y[0] += x;
            y[1] += x;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_fall_on_the_beats_of_every_section_and_lap() {
        let mut s = Session::default();
        s.timing(session::Marker {
            frame: 60_000,
            bpm: 90.into(),
            meter: 3,
        })
        .unwrap();
        let mut c = Click::new(&s, false);
        let mut out = vec![[0f32; 2]; 260_000];
        c.add(0, &mut out);
        assert!(out.iter().all(|y| *y == [0.; 2]), "off at first");
        c.on = true;
        // In uneven blocks, which must not matter.
        let mut at = 0;
        for n in [7usize, 256, 1000].iter().cycle() {
            let end = (at + n).min(out.len());
            let first = at as u64;
            c.add(first, &mut out[at..end]);
            at = end;
            if at == out.len() {
                break;
            }
        }
        // Loud right after a beat and silent before the next one.
        let loud = |f: usize| out[f..f + 400].iter().fold(0f32, |m, y| m.max(y[0]));
        let mut beats = vec![0usize, 24_000, 48_000];
        beats.extend((0..6).map(|n| 60_000 + n * 32_000));
        for (i, &b) in beats.iter().enumerate() {
            let bar = b == 0 || b >= 60_000 && (b - 60_000).is_multiple_of(96_000);
            let level = loud(b);
            assert!((level > 0.3) == bar && level > 0.15, "beat {i}: {level}");
            let next = beats.get(i + 1).copied().unwrap_or(b + 20_000);
            assert_eq!(loud(next - 401), 0., "beat {i}");
        }
        // Round a loop it starts over with the loop.
        let mut c = Click::new(&s, false);
        c.lap = Some(session::launcher::Lap {
            from: 24_000,
            to: 48_000,
        });
        c.on = true;
        let mut out = vec![[0f32; 2]; 400];
        c.add(72_000, &mut out);
        assert!(out.iter().any(|y| y[0] > 0.1));
    }
}
