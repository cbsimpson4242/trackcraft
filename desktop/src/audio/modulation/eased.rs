// SPDX-License-Identifier: GPL-3.0-or-later
//! Routes that move a setting of a sound device gently, and what goes with
//! them.
//!
//! Most settings go in a straight line from tick to tick. With a gentle route
//! the device goes towards what the route adds by a share of the way in each
//! tick, about two milliseconds for the first devices and six for the later
//! ones, so that square waves and random steps do not click. A curve or a knob
//! below it is not held up. The sound devices had modulation of their own once,
//! which did just that, and what older projects made with it is turned into
//! such routes. They sound the same to the bit.
//!
//! - A modulator with a gentle route has its settings and amounts exactly where
//!   they were put, without the way through 0 to 1 and back.
//! - A macro whose routes are all gentle follows its curve to the end of the
//!   tick, like the settings that it moves.
//! - A follower that listens to what comes in is played by the devices
//!   themselves for its gentle routes. All others hear it a block later.
//! - A random modulator can have a fixed series, the numbers of which are the
//!   same for every modulator that is set alike.
use super::{kernel::Moment, kernel::State, sift::Sift, Kind, Modulator};
use crate::{
    audio::{
        automation::{Line, Param, TICK},
        routing::Key,
        sound::{Clock, Grid, Random},
    },
    session::Rate,
};

/// What the program calls the modulators that it makes of an older sheet.
pub const NAMES: [&str; 8] = ["LFO 1", "LFO 2", "Follower", "Random", "Macro 1", "Macro 2", "Macro 3", "Macro 4"];
/// The place of the fixed series among the settings of a random modulator.
pub const FIXED: usize = 7;
/// That of the length that takes the place of the one in the list.
pub const LENGTH: usize = 8;
/// More of them could not be told apart as a share of the range.
pub const MOST_SERIES: f32 = 65_535.;
pub static SERIES: Grid = Grid {
    coarse: 1.,
    fine: 1.,
    digits: 0,
    suffix: "",
};

/// Whether this setting can be moved gently.
pub fn meets(to: &Param) -> bool {
    matches!(to, Param::Module { .. })
}
pub(super) fn some(m: &Modulator) -> bool {
    m.routes.iter().any(|r| r.eased && meets(&r.to))
}
pub(super) fn all(m: &Modulator) -> bool {
    some(m) && m.routes.iter().all(|r| r.eased && meets(&r.to))
}
/// A follower of what comes in ahead of the devices.
pub(super) fn near(m: &Modulator) -> bool {
    m.kind == Kind::Follower && m.ear().is_some_and(|e| e.key == Key::Own)
}
/// A random series at some place, counted in steps, from -1 to 1.
pub(super) fn series(seed: u32, cycles: f64, smooth: f32) -> f32 {
    let clock = Clock::Beats(1.);
    Random { clock, smooth, seed }.at(cycles)
}

/// A follower that the sound devices play as their input comes in.
pub struct Near {
    /// Knows where the song is, and where what it hears is kept.
    pub(in crate::audio) line: Line,
    state: State,
    sift: Sift,
    rate: Rate,
    /// Its settings on this tick.
    set: Vec<f32>,
}
impl Near {
    pub(super) fn new(id: u16, count: usize, rate: Rate) -> Self {
        let param = Param::Modulator {
            modulator: id,
            kind: Kind::Follower,
            param: 0,
        };
        Self {
            line: Line::fixed(param, 0., rate),
            state: State::at(rate),
            sift: Sift::default(),
            rate,
            set: Vec::with_capacity(count),
        }
    }
    /// Go on with what an earlier one has heard. `next` is the frame that comes.
    pub(in crate::audio) fn go_on(&mut self, old: &mut Self, next: u64) {
        if let (Some(to), Some(from)) = (&self.line.sway, &old.line.sway) {
            to.near_after(from, old.line.heard(next | (TICK - 1)) + 1);
        }
        self.line.follow(&old.line);
        std::mem::swap(&mut self.state, &mut old.state);
        std::mem::swap(&mut self.sift, &mut old.sift);
    }
    /// A tick begins, and this is the last frame of it. Whoever asks about the
    /// tick is told what was heard up to its beginning.
    pub(in crate::audio) fn mark(&mut self, last: u64, first: bool) {
        let Some(sway) = &self.line.sway else { return };
        let last = self.line.heard(last);
        if first {
            sway.silent();
        }
        sway.settings(last, &mut self.set);
        if !self.set.is_empty() {
            let now = Moment::default();
            let [x, _] = self.state.read(Kind::Follower, &self.set, &now, 0);
            sway.say(last + 1 - TICK as i64..last + 1, x);
        }
    }
    /// The frames of the tick, or a part of them.
    pub(in crate::audio) fn hear(&mut self, sound: &[f32]) {
        if self.set.is_empty() {
            return;
        }
        let mut heard = [0.; TICK as usize];
        let n = (sound.len() / 2).min(heard.len());
        let cuts = [self.set[4], self.set[5]];
        if Sift::idle(cuts) {
            for (y, f) in heard.iter_mut().zip(sound.chunks_exact(2)) {
                *y = f[0].abs().max(f[1].abs());
            }
        } else {
            let mut both = [[0.; 2]; TICK as usize];
            for (y, f) in both.iter_mut().zip(sound.chunks_exact(2)) {
                *y = [f[0], f[1]];
            }
            self.sift.run((cuts, self.rate), &both[..n], &mut heard[..n]);
        }
        let now = Moment::default();
        self.state.advance(Kind::Follower, &self.set, &now, 0., &heard[..n]);
    }
}
