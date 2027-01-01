// SPDX-License-Identifier: GPL-3.0-or-later
//! Sweeps in time with the song: the chorus, the flanger, the phaser and the
//! tremolo. A cycle is a note value long, and its place follows from the song
//! position, or from the last bar line, or from nothing but itself.
use super::{super::kit::choice, *};

const PHASES: &[&str] = &["Song", "Bar", "Free"];
pub(super) const PHASE: Spec = pick("Phase", PHASES, 0).later();
pub(super) const BEATS: Spec = log("Beats", 0.125, 16., 4., Beats).later();
const BAR: usize = 1;
const FREE: usize = 2;
/// How long a whole turn takes that is made up for at a bar line, in seconds.
const CATCH_UP: f64 = 0.06;

/// Where the switch, the note value and the choice of a phase are.
pub(in crate::audio::sound) fn places(kind: Kind) -> Option<[usize; 3]> {
    let end = kind.specs().len();
    Some(match kind {
        Kind::Chorus | Kind::Flanger => [end - 3, end - 2, end - 1],
        Kind::Phaser | Kind::Tremolo => [2, 3, end - 1],
        _ => return None,
    })
}
/// Length of a cycle in beats, if it goes by the song.
pub(in crate::audio::sound) fn length(kind: Kind, p: &[f32]) -> Option<f32> {
    let [sync, beats, _] = places(kind)?;
    (p[sync] >= 0.5).then(|| division(p[beats]))
}
/// Whether it turns by itself, so that nothing says where it would be.
pub(in crate::audio::sound) fn free(m: &Module) -> bool {
    let way = places(m.kind).map(|at| choice(m.params[at[2]]));
    way == Some(FREE) && length(m.kind, &m.params).is_some()
}

/// How a sweep runs during one tick.
pub(super) struct Pace {
    /// Turns with every frame.
    pub step: f64,
    way: usize,
    beats: Option<f64>,
}
impl Pace {
    pub fn of(kind: Kind, p: &[f32], t: &Tick) -> Self {
        let rate = t.rate.f64();
        let beats = length(kind, p).map(f64::from);
        Self {
            step: match beats {
                Some(beats) => t.bpm / (60. * rate * beats),
                None => p[1] as f64 / rate,
            },
            way: places(kind).map_or(0, |at| choice(p[at[2]])),
            beats,
        }
    }
    /// Place and step of one that turns with `step`, which is `now` on. With
    /// `fresh` there is nothing to go on from.
    pub fn go(&self, now: f64, step: f64, t: &Tick, fresh: bool) -> (f64, f64) {
        let song = |from: f64| ((t.frame as f64 + from) * step).rem_euclid(1.);
        let Some(beats) = self.beats else {
            return (if fresh { song(0.) } else { now }, step);
        };
        match self.way {
            BAR => {
                let aim = t.since_bar() / beats * (step / self.step);
                let aim = aim.rem_euclid(1.);
                let off = (now - aim + 0.5).rem_euclid(1.) - 0.5;
                if fresh || off.abs() < 1e-9 {
                    return (aim, step);
                }
                // A bar line that no cycle ends on: quickly there, not at once.
                let most = TICK as f64 / (CATCH_UP * t.rate.f64());
                (now, step - off.clamp(-most, most) / TICK as f64)
            }
            FREE if !fresh => (now, step),
            _ => (song(t.origin), step),
        }
    }
}
impl Tick {
    /// Quarter notes since the last bar line.
    fn since_bar(&self) -> f64 {
        let [line, measure] = self.bar;
        let beat = (self.frame as f64 + self.origin) * self.bpm / (60. * self.rate.f64());
        // A bar line is where it should be, whatever the last bit says.
        (beat - line + 1e-9).rem_euclid(measure) - 1e-9
    }
}
impl Fx {
    /// Which of the four this is, if it is one.
    pub(super) fn sweeps(&self) -> Option<Kind> {
        Some(match &self.state {
            State::Chorus(_) => Kind::Chorus,
            State::Flanger(_) => Kind::Flanger,
            State::Phaser(..) => Kind::Phaser,
            State::Tremolo => Kind::Tremolo,
            _ => return None,
        })
    }
    /// Where the sweep is, for tests.
    #[cfg(test)]
    pub(in crate::audio::sound) fn turn(&self) -> f64 {
        let deep = self.deep.as_ref().and_then(|d| d.turn());
        deep.unwrap_or(self.phase[0])
    }
}
