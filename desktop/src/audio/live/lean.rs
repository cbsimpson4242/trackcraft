// SPDX-License-Identifier: GPL-3.0-or-later
//! Playing without what is late. A device that looks ahead makes everything
//! behind it that much later under the fingers. Whoever would rather do without
//! its sound than wait for it has it left out while something is played live:
//! on the played tracks and on every bus that their sound reaches, each effect
//! that has a latency is taken for deactivated. Everywhere else, in every
//! export and as soon as nobody plays, it is there as ever. The project does
//! not hear of it.
use super::change::Hold;
use crate::{
    audio::sound::Module,
    session::{Lane, Rate, Session},
};
use anyhow::Result;
use std::borrow::Cow;

/// Deactivate what is late in a list, as deep down as that is enough.
fn thin(list: &mut [Module], rate: Rate) -> bool {
    let mut any = false;
    for m in list.iter_mut().filter(|m| m.on && !m.off) {
        if m.latency_at(rate) == 0 {
            continue;
        }
        any = true;
        m.chains.iter_mut().for_each(|c| {
            thin(c, rate);
        });
        // What is off inside of it counts no more once it is built.
        let mut built = m.clone();
        settle(&mut built);
        m.off = built.latency_at(rate) > 0;
    }
    any
}
fn settle(m: &mut Module) {
    for m in m.chains.iter_mut().flatten() {
        m.on &= !m.off;
        settle(m);
    }
}
fn thin_lane(l: &mut Lane, rate: Rate) -> bool {
    let mut any = false;
    l.lanes_mut(&mut |l| {
        any |= l.sound.enabled && thin(&mut l.sound.modules, rate);
        let late = l.plugin.as_ref().filter(|p| !p.instrument() && p.latency(rate) > 0);
        if late.is_some() && !l.bypass && !l.rest.plugin {
            l.rest.plugin = true;
            any = true;
        }
    });
    any
}
impl Session {
    /// The project without what is late behind these tracks while they are
    /// played, or as it is where nothing is.
    pub(in crate::audio) fn without_late(&self, played: &[usize], hold: &Hold) -> Result<Cow<'_, Self>> {
        let split = {
            let awake = self.awake();
            super::Part::both(&awake, played, hold)?[0].split.clone()
        };
        let mut s = self.clone();
        let (rate, tracks) = (self.rate, self.tracks.len());
        let mut any = false;
        for (i, t) in s.tracks.iter_mut().enumerate() {
            any |= split.has(super::Side::Live, i) && thin_lane(&mut t.lane, rate);
        }
        for (k, b) in s.routing.buses.iter_mut().enumerate() {
            let live = split.has(super::Side::Live, tracks + k) && b.effects.enabled;
            any |= live && thin(&mut b.effects.modules, rate);
        }
        Ok(if any { Cow::Owned(s) } else { Cow::Borrowed(self) })
    }
}
