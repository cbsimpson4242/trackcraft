// SPDX-License-Identifier: GPL-3.0-or-later
//! What the first effects can do beyond their first form. As long as nothing of
//! it is in use, `Fx` runs as it always did, bit for bit. Otherwise a second
//! machine takes over in a short crossfade, and gives back the same way.
use super::*;

/// How long one form takes over from another.
fn fade(rate: Rate) -> f32 {
    0.02 * rate.f32()
}

pub(super) trait Form: Send {
    /// Zero for the first form. With another number the form starts afresh.
    fn wanted(&self, p: &[f32]) -> usize;
    fn begin(&mut self, form: usize);
    /// How long it has to run before it can be heard, in milliseconds, so that
    /// its lines are full.
    fn lead(&self) -> f32;
    fn tick(&mut self, p: &[f32], t: &Tick);
    /// `key` is the note played last, or zero.
    fn run(&mut self, p: &Ramp, buf: &mut [f32], key: u8);
    #[cfg(test)]
    fn turn(&self) -> f64 {
        0.
    }
}
/// One place for each of two forms that overlap.
pub(super) struct Deep {
    units: [Box<dyn Form>; 2],
    /// The unit that is heard and the one before it. None is the first form.
    now: Option<usize>,
    old: Option<usize>,
    form: usize,
    /// Below zero while the lines of the new one fill.
    fade: f32,
    fresh: bool,
}
impl Deep {
    pub fn new(kind: Kind, rate: Rate) -> Option<Self> {
        let unit = || -> Option<Box<dyn Form>> {
            Some(match kind {
                Kind::Chorus | Kind::Flanger | Kind::Phaser => Box::new(swirl::Swirl::new(kind, rate)),
                Kind::Crusher => Box::new(crush::Crush::new()),
                Kind::FreqShift => Box::new(shift::Shift::new(rate)),
                _ => return None,
            })
        };
        Some(Self {
            units: [unit()?, unit()?],
            now: None,
            old: None,
            form: 0,
            fade: 1.,
            fresh: true,
        })
    }
    /// True if the first form is needed for the next frames.
    pub fn plain(&self) -> bool {
        self.now.is_none() || self.fade < 1. && self.old.is_none()
    }
    #[cfg(test)]
    pub fn turn(&self) -> Option<f64> {
        Some(self.units[self.now?].turn())
    }
    pub fn busy(&self) -> bool {
        self.now.is_some() || self.fade < 1.
    }
    /// Returns whether the first form comes back and has to start afresh.
    pub fn tick(&mut self, p: &[f32], t: &Tick) -> bool {
        let form = self.units[0].wanted(p);
        let mut back = false;
        if form != self.form && self.fade >= 1. {
            self.old = self.now;
            self.now = (form > 0).then_some(match self.old {
                Some(0) => 1,
                _ => 0,
            });
            if let Some(i) = self.now {
                self.units[i].begin(form);
            }
            back = form == 0;
            self.form = form;
            // What is set from the start has nothing to take over from.
            let lead = self.units[0].lead() * t.rate.f32() / 1000.;
            self.fade = if self.fresh { 1. } else { -lead / fade(t.rate) };
        }
        self.fresh = false;
        let both = [self.now, self.old.filter(|_| self.fade < 1.)];
        for i in both.into_iter().flatten() {
            self.units[i].tick(p, t);
        }
        back
    }
    /// `first` is what the first form made of `x`, if it was asked.
    pub fn run(&mut self, p: &Ramp, x: &[f32], first: &mut [f32], key: u8) {
        let mut one = |i: Option<usize>, buf: &mut [f32]| {
            if let Some(i) = i {
                buf.copy_from_slice(x);
                self.units[i].run(p, buf, key);
            }
        };
        if self.fade >= 1. {
            one(self.now, first);
            return;
        }
        let mut old = [0.; TICK * 2];
        let old = &mut old[..first.len()];
        old.copy_from_slice(first);
        let step = 1. / fade(p.rate);
        one(self.old, old);
        one(self.now, first);
        for (y, old) in first.chunks_exact_mut(2).zip(old.chunks_exact(2)) {
            let t = self.fade.max(0.);
            let t = t * t * (3. - 2. * t);
            for (y, old) in y.iter_mut().zip(old) {
                *y = old + (*y - old) * t;
            }
            self.fade = (self.fade + step).min(1.);
        }
    }
}
