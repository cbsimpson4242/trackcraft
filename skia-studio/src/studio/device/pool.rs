// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices that are shown away from their page: by the mixer, for a gain
//! reduction beside a meter or for a small picture. They are there once for
//! all windows. A device that a page shows as well is heard through the tap of
//! that page, since the engine writes to one tap for each device.
use super::*;

/// Most devices that are watched for this.
pub const MOST: usize = 96;
/// Most of them that are worked out anew for one picture. While strips fly by,
/// the others are there with the next ones.
const FRESH: usize = 16;
/// Gain reductions that are kept, and seconds from one to the next.
pub const CUTS: usize = 64;
const EACH: f32 = 0.05;

/// Whose device, in which chain there, and its address.
pub type Which = (Place, Way, u16);
/// One of them.
pub struct Seen {
    which: Which,
    pub shown: Shown,
    /// Gain reduction in decibels above zero, the oldest first.
    pub cuts: std::collections::VecDeque<f32>,
    /// The deepest since the last one was kept, and for how long.
    deep: f32,
    since: f32,
}
#[derive(Default)]
pub struct Pool {
    all: Vec<Seen>,
    clock: Option<Instant>,
    /// The next picture shows more than this one, whatever else happens.
    pub late: bool,
}
/// How many bands of a device report a gain reduction, if it does that.
pub fn reports(kind: Kind) -> Option<usize> {
    match kind {
        Kind::CompPlus | Kind::UpDown | Kind::Expander | Kind::DeEsser | Kind::TruePeak => Some(1),
        Kind::Compressor | Kind::Limiter | Kind::Gate => Some(1),
        Kind::Multiband | Kind::Clipper => Some(4),
        _ => None,
    }
}
impl Seen {
    /// Gain reduction now, in decibels above zero.
    pub fn cut(&self) -> f32 {
        let bands = reports(self.shown.module.kind).unwrap_or(0);
        let least = self.shown.levels[..bands].iter();
        -least.fold(0f32, |a, v| a.min(*v))
    }
    fn listen(&mut self, seconds: f32) {
        self.shown.listen(seconds);
        self.deep = self.deep.max(self.cut());
        self.since += seconds;
        if self.since >= EACH {
            self.since = 0.;
            if self.cuts.len() == CUTS {
                self.cuts.pop_front();
            }
            self.cuts.push_back(std::mem::take(&mut self.deep));
        }
    }
}
impl Pool {
    pub fn find(&self, which: Which) -> Option<&Seen> {
        self.all.iter().find(|s| s.which == which)
    }
    /// Join what the engine is asked to report to pages.
    pub(super) fn join(&mut self, all: &mut Vec<(Place, Way, u16, Arc<Tap>)>) {
        for s in &mut self.all {
            let (place, way, id) = s.which;
            let same = |x: &&(Place, Way, u16, Arc<Tap>)| (x.0, x.1, x.2) == s.which;
            // The first in this order is the one that the engine writes to.
            let there = all.iter().filter(same).min_by_key(|x| Arc::as_ptr(&x.3));
            match there.map(|x| x.3.clone()) {
                Some(tap) if Arc::ptr_eq(&tap, &s.shown.tap) => {}
                Some(tap) => {
                    s.shown.seen = tap.count();
                    s.shown.tap = tap;
                }
                None => all.push((place, way, id, s.shown.tap.clone())),
            }
        }
    }
}
impl Studio {
    /// Follow these devices, and forget the others.
    pub(in crate::studio) fn pool_tick(&mut self, wanted: &[Which]) {
        let mut pool = std::mem::take(&mut self.mixer.pool);
        let bpm = self.now.session.bpm_at(self.cursor);
        let rate = self.now.session.chosen;
        let mut old = std::mem::take(&mut pool.all);
        let mut fresh = 0;
        pool.late = false;
        for &(place, way, id) in wanted {
            if pool.all.len() == MOST || pool.find((place, way, id)).is_some() {
                continue;
            }
            let s = &self.now.session;
            let (owner, patch) = match place {
                Place::Track(i) => {
                    let l = s.tracks.get(i).and_then(|t| t.lane.within(way.path()));
                    (Some(Owner::Track(i)), l.map(|l| &l.sound))
                }
                Place::Bus(i) => {
                    let b = s.routing.buses.get(i);
                    (b.map(|b| Owner::Bus(b.id)), b.map(|b| &b.effects))
                }
            };
            let Some((owner, patch)) = owner.zip(patch) else {
                continue;
            };
            let Some(m) = patch.index_of(id).and_then(|k| patch.module(k)) else {
                continue;
            };
            let mut now = m.clone();
            self.device_moved(owner, way, &mut now);
            let which = (place, way, id);
            let same = |x: &Seen| x.which == which && x.shown.module.kind == now.kind && x.shown.runs_at(rate);
            let found = old.iter().position(same);
            if found.is_none() {
                fresh += 1;
                pool.late = true;
                if fresh > FRESH {
                    continue;
                }
            }
            let seen = match found {
                Some(k) => {
                    let mut x = old.swap_remove(k);
                    if x.shown.module != now || x.shown.bpm != bpm {
                        x.shown.module = now;
                        x.shown.bpm = bpm;
                        x.shown.work_out();
                    }
                    x
                }
                None => Seen {
                    which,
                    shown: Shown::new(0, now, (bpm, rate)),
                    cuts: Default::default(),
                    deep: 0.,
                    since: 0.,
                },
            };
            pool.all.push(seen);
        }
        let now = Instant::now();
        let seconds = pool.clock.replace(now);
        let seconds = seconds.map_or(0.016, |t| now.duration_since(t).as_secs_f32());
        match self.play.is_some() {
            true => pool
                .all
                .iter_mut()
                .for_each(|s| s.listen(seconds.min(0.25))),
            false => {
                for s in &mut pool.all {
                    s.shown.quiet();
                    s.cuts.clear();
                }
            }
        }
        self.mixer.pool = pool;
    }
}
