// SPDX-License-Identifier: GPL-3.0-or-later
//! Bars and beats of a sequence, in the meters of the place where its clip
//! lies. Its first tick begins the first bar, unless the clip itself begins on
//! a bar line of the song. A meter that changes under the clip begins a new bar.
use crate::session::{tempo, Section, BAR, PPQ, STEP};

/// Ticks of a whole note.
const WHOLE: u32 = PPQ * 4;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Turn {
    at: u32,
    /// Ticks in a bar and in a beat.
    bar: u32,
    beat: u32,
    /// Bars before it.
    first: u32,
}
/// Never empty, and the first one is at zero.
#[derive(Clone, Debug, PartialEq)]
pub struct Meters(Vec<Turn>);
impl Default for Meters {
    fn default() -> Self {
        Self(vec![Turn {
            at: 0,
            bar: BAR,
            beat: PPQ,
            first: 0,
        }])
    }
}
impl Meters {
    /// Meters from ticks in order. The first one counts from zero on.
    pub fn new(list: &[(u32, u8, u8)]) -> Self {
        let mut out: Vec<Turn> = vec![];
        for &(at, over, under) in list {
            let beat = WHOLE / u32::from(under.max(1));
            let mut turn = Turn {
                at,
                bar: beat * u32::from(over.max(1)),
                beat,
                first: 0,
            };
            match out.last() {
                None => turn.at = 0,
                Some(l) if at <= l.at => continue,
                Some(l) => {
                    let same = (l.bar, l.beat) == (turn.bar, turn.beat);
                    if same && (at - l.at).is_multiple_of(l.bar) {
                        continue;
                    }
                    turn.first = l.first + (at - l.at).div_ceil(l.bar);
                }
            }
            out.push(turn);
        }
        match out.is_empty() {
            true => Self::default(),
            false => Self(out),
        }
    }
    /// Those under a clip from one frame to another. `tick` tells the tick of
    /// the sequence at a frame of the song.
    pub fn under(map: &[Section], (start, end): (u64, u64), tick: impl Fn(u64) -> f64) -> Self {
        let here = tempo::at(map, start);
        let whole = |frame: u64| tick(frame).round().max(0.) as u32;
        let mut list = vec![(0, here.meter, here.under)];
        if tempo::nearest_line(map, start, Section::measure).abs_diff(start) <= 1 {
            list.push((whole(start), here.meter, here.under));
        }
        // Where only the tempo changes, the bars go on.
        let later = map.iter().filter(|s| s.lead == 0.);
        let later = later.filter(|s| start < s.frame && s.frame < end);
        list.extend(later.map(|s| (whole(s.frame), s.meter, s.under)));
        Self::new(&list)
    }
    fn turn(&self, tick: u32) -> (Turn, u32) {
        let i = self.0.partition_point(|t| t.at <= tick) - 1;
        let end = self.0.get(i + 1).map_or(u32::MAX, |t| t.at);
        (self.0[i], end)
    }
    /// Ticks in the bar at a tick, and in one of its beats.
    pub fn sizes(&self, tick: u32) -> (u32, u32) {
        let t = self.turn(tick).0;
        (t.bar, t.beat)
    }
    pub fn is_bar(&self, tick: u32) -> bool {
        let t = self.turn(tick).0;
        (tick - t.at).is_multiple_of(t.bar)
    }
    pub fn is_beat(&self, tick: u32) -> bool {
        let t = self.turn(tick).0;
        ((tick - t.at) % t.bar).is_multiple_of(t.beat)
    }
    /// The grid line at or before a tick, and the one after it. Every bar
    /// begins a grid of its own. Steps longer than a bar count in whole bars.
    fn around(&self, tick: u32, step: u32) -> (u32, u32) {
        let (t, end) = self.turn(tick);
        let step = step.max(1);
        let (bar, step) = match step >= t.bar {
            true => (step.div_ceil(t.bar) * t.bar, step.div_ceil(t.bar) * t.bar),
            false => (t.bar, step),
        };
        let start = t.at + (tick - t.at) / bar * bar;
        let line = start + (tick - start) / step * step;
        let next = (line.saturating_add(step)).min(start.saturating_add(bar));
        (line, next.min(end))
    }
    pub fn floor(&self, tick: u32, step: u32) -> u32 {
        self.around(tick, step).0
    }
    /// Number of a grid line in its bar.
    pub fn nth(&self, line: u32, step: u32) -> u32 {
        let t = self.turn(line).0;
        (line - t.at) % t.bar / step.max(1)
    }
    /// The first line after the one at or before a tick.
    pub fn after(&self, tick: u32, step: u32) -> u32 {
        self.around(tick, step).1
    }
    pub fn near(&self, tick: f64, step: u32) -> i64 {
        if tick < 0. {
            // Drags may reach out in front of the sequence.
            return (tick / f64::from(step)).round() as i64 * i64::from(step);
        }
        let (line, next) = self.around(tick as u32, step);
        match tick - f64::from(line) < f64::from(next) - tick {
            true => line.into(),
            false => next.into(),
        }
    }
    /// Every line from the one at or before `from` up to `to`.
    pub fn lines(&self, step: u32, from: f64, to: f64, mut f: impl FnMut(u32)) {
        let mut tick = self.floor(from.max(0.) as u32, step);
        while f64::from(tick) <= to {
            f(tick);
            tick = self.after(tick, step);
        }
    }
    /// Bar and beat, from one on, and the ticks after that.
    pub fn count(&self, tick: u32) -> (u32, u32, u32) {
        let t = self.turn(tick).0;
        let gone = tick - t.at;
        let rest = gone % t.bar;
        (t.first + gone / t.bar + 1, rest / t.beat + 1, rest % t.beat)
    }
    /// The tick of a beat in a bar, both from zero on.
    pub fn start(&self, bar: i64, beat: i64) -> i64 {
        let i = self.0.partition_point(|t| i64::from(t.first) <= bar.max(0)) - 1;
        let t = self.0[i];
        i64::from(t.at) + (bar - i64::from(t.first)) * i64::from(t.bar) + beat * i64::from(t.beat)
    }
    /// Bar, beat and sixteenth inside the sequence, with any leftover ticks.
    pub fn place(&self, tick: u32) -> String {
        let (bar, beat, rest) = self.count(tick);
        let more = match rest % STEP {
            0 => String::new(),
            t => told!(" + {t} ticks", t),
        };
        format!("{bar}.{beat}.{}{more}", rest / STEP + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{tempo::frame, Session};

    #[test]
    fn four_quarters_are_as_they_always_were() {
        let m = Meters::default();
        for step in [60, 80, 120, 160, 240, 480, BAR, BAR * 2] {
            for tick in (0..BAR * 5).step_by(7) {
                assert_eq!(m.floor(tick, step), tick / step * step);
                let g = f64::from(step);
                let near = (f64::from(tick) / g).round() * g;
                assert_eq!(m.near(tick.into(), step), near as i64);
            }
        }
        assert_eq!(m.place(BAR + PPQ * 2 + STEP + 7), "2.3.2 + 7 ticks");
        assert_eq!(m, Meters::new(&[(0, 4, 4), (BAR * 3, 4, 4)]));
    }
    #[test]
    fn bars_of_any_meter_begin_a_grid_of_their_own() {
        let m = Meters::new(&[(0, 7, 8), (4_000, 5, 16)]);
        let mut quarters = vec![];
        m.lines(PPQ, 0., 4_700., |t| quarters.push(t));
        let own = [
            0, 480, 960, 1_440, 1_680, 2_160, 2_640, 3_120, 3_360, 3_840, 4_000, 4_480, 4_600,
        ];
        assert_eq!(quarters, own);
        assert_eq!((m.near(1_570., PPQ), m.near(1_550., PPQ)), (1_680, 1_440));
        let bars: Vec<u32> = (0..4_700).filter(|t| m.is_bar(*t)).collect();
        assert_eq!(bars, [0, 1_680, 3_360, 4_000, 4_600]);
        assert_eq!(m.place(1_680 + 240 * 3 + 120), "2.4.2");
        assert_eq!(
            (m.count(4_000), m.count(4_600 + 130)),
            ((4, 1, 0), (5, 2, 10))
        );
        for tick in [0, 1_680 + 720, 4_000, 4_600 + 120] {
            let (bar, beat, rest) = m.count(tick);
            assert_eq!(
                m.start(bar as i64 - 1, beat as i64 - 1),
                i64::from(tick - rest)
            );
        }
        assert!(m.is_beat(240) && !m.is_beat(120) && m.is_beat(4_120));
    }
    #[test]
    fn a_clip_has_the_meters_of_its_place() -> anyhow::Result<()> {
        let mut s = Session::default();
        s.add_meter(0, 3, 4)?;
        s.add_meter(s.ahead(0, 12.), 7, 8)?;
        let map = s.sections();
        let at = |beat: f64| frame(&map, beat);
        let tick = |from: f64, offset: f64| {
            let map = &map;
            move |f: u64| (tempo::beat(map, f as f64) - from + offset) * f64::from(PPQ)
        };
        // It begins in one meter and ends in another.
        let m = Meters::under(&map, (at(9.), at(17.)), tick(9., 0.));
        assert_eq!(m, Meters::new(&[(0, 3, 4), (PPQ * 3, 7, 8)]));
        // The part of a clip that begins with a bar of the song.
        let m = Meters::under(&map, (at(12.), at(16.)), tick(12., 4.));
        assert_eq!(m, Meters::new(&[(0, 7, 8), (PPQ * 4, 7, 8)]));
        // Elsewhere it counts from its own first tick.
        let m = Meters::under(&map, (at(1.), at(5.)), tick(1., 0.));
        assert_eq!(m, Meters::new(&[(0, 3, 4)]));
        Ok(())
    }
}
