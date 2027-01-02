// SPDX-License-Identifier: GPL-3.0-or-later
//! Repeats that go on when the mix is made again while it plays, and sweeps that
//! no song position would lead back to where they were. A rack for the
//! same sound goes on as a whole. In one that was changed, each delay that is
//! still there goes on with all that is inside of it, and one that was changed
//! itself, or has other devices in its places now, keeps at least its tape and
//! what moves along it.
//!
//! All of this is worked out between two blocks, without memory of its own.
use super::{hosted::Slot, *};

/// Whether it has to go on, as it repeats what it heard or runs free. A reverb
/// without devices in its loop is heard again from some time before.
fn goes_on(m: &Module) -> bool {
    rounds::loops(m.kind) || fx::pace::free(m) || rounds::roams(m.kind) && m.held()
}
impl Patch {
    /// Whether anything in it has to go on.
    pub(super) fn repeats(&self) -> bool {
        fn any(list: &[Module]) -> bool {
            let mut on = list.iter().filter(|m| m.on);
            on.any(|m| goes_on(m) || m.chains.iter().any(|c| any(c)))
        }
        self.enabled && any(&self.modules)
    }
}
impl Rack {
    /// Go on as a whole in front of a run-up, which is not to be heard again.
    /// Only what repeats or runs free needs that.
    pub(super) fn resume_ahead(&mut self, old: &mut Self) {
        let alone = self.key.is_none() && self.ears.is_empty();
        let same = self.latency == old.latency && self.rate == old.rate;
        let repeats = self.made.as_ref().is_some_and(|p| p.repeats());
        if repeats && alone && same && self.made == old.made && self.resume(old) {
            self.resumed = true;
        }
    }
    /// The next frames are only a run-up. A rack that goes on has had them.
    pub(in crate::audio) fn run_up(&mut self, frames: usize) {
        if std::mem::take(&mut self.resumed) {
            self.skip = frames;
        }
    }
    /// Let these frames go by if they have been heard already, and the next ones
    /// follow on them.
    pub(super) fn skips(&mut self, buf: &mut [f32], start: u64) -> bool {
        let frames = buf.len() / 2;
        if self.skip < frames || self.next != Some(start + self.skip as u64) {
            self.skip = 0;
            return false;
        }
        self.skip -= frames;
        buf.fill(0.);
        true
    }
    /// Take every delay along that both racks have.
    pub(in crate::audio) fn keep_rounds(&mut self, old: &mut Self) {
        let (Some(made), Some(before)) = (self.made.take(), old.made.take()) else {
            return;
        };
        if self.rate == old.rate {
            self.keep_list(old, &made.modules, &before);
            self.retime();
        }
        (self.made, old.made) = (Some(made), Some(before));
    }
    fn keep_list(&mut self, old: &mut Self, list: &[Module], before: &Patch) {
        for m in list.iter().filter(|m| m.on) {
            let was = before.index_of(m.id).and_then(|i| before.module(i));
            let was = was.filter(|w| (goes_on(m) || goes_on(w)) && w.kind == m.kind && w.on);
            if was.is_some_and(|was| self.keep(old, m, was)) {
                continue;
            }
            for c in &m.chains {
                self.keep_list(old, c, before);
            }
        }
    }
    /// True if it goes on with all that is inside.
    fn keep(&mut self, old: &mut Self, m: &Module, was: &Module) -> bool {
        let mut slots = [&mut self.hosted, &mut old.hosted].map(|d| match d {
            Some(d) => &mut d.slots[..],
            None => &mut [],
        });
        let new = self.modules.iter_mut().find_map(|p| p.find(m.id));
        let old = old.modules.iter_mut().find_map(|p| p.find(m.id));
        let (Some(new), Some(old)) = (new, old) else {
            return false;
        };
        if new.lag != old.lag {
            return false;
        }
        if m == was && hosts(m, &mut slots, &mut |a, b| a.like(b)) {
            new.go_on(old);
            hosts(m, &mut slots, &mut |a, b| {
                a.go_on(b);
                true
            });
            return true;
        }
        match (&mut new.dsp, &mut old.dsp) {
            (Dsp::Fx(new), Dsp::Fx(old)) => new.go_on(old),
            (Dsp::Device(new), Dsp::Device(old)) => {
                if let (Some(new), Some(old)) = (new.echoes(), old.echoes()) {
                    new.go_on(old);
                } else if let (Some(new), Some(old)) = (new.space(), old.space()) {
                    new.go_on(old);
                }
            }
            (Dsp::Reverb(new), Dsp::Reverb(old)) => new.go_on(old),
            _ => return false,
        }
        new.kept = true;
        false
    }
}
/// Ask about every plug-in inside of a device, as both racks have it. False as
/// soon as one of them is not there or says so.
fn hosts(
    m: &Module,
    slots: &mut [&mut [Slot]; 2],
    f: &mut dyn FnMut(&mut Slot, &mut Slot) -> bool,
) -> bool {
    m.chains.iter().flatten().filter(|m| m.on).all(|m| {
        let own = m.hosted.is_none() || {
            let [new, old] = slots;
            let new = new.iter_mut().find(|s| s.id == m.id);
            let old = old.iter_mut().find(|s| s.id == m.id);
            new.zip(old).is_some_and(|(a, b)| f(a, b))
        };
        own && hosts(m, slots, f)
    })
}
impl Proc {
    /// Become what `old` is, in the place that this one has.
    fn go_on(&mut self, old: &mut Self) {
        std::mem::swap(self, old);
        self.settle(old);
    }
    /// What belongs to the place and not to the device comes back from `old`,
    /// for all that is inside as well, which has been swapped with it.
    fn settle(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.own, &mut old.own);
        std::mem::swap(&mut self.mods, &mut old.mods);
        std::mem::swap(&mut self.tap, &mut old.tap);
        std::mem::swap(&mut self.over, &mut old.over);
        std::mem::swap(&mut self.ear, &mut old.ear);
        for (n, line) in &mut old.lines {
            if let Some((_, l)) = self.lines.iter_mut().find(|l| l.0 == *n) {
                line.follow(l);
            }
        }
        std::mem::swap(&mut self.lines, &mut old.lines);
        // Where a curve is gone the setting goes back to where it was set.
        self.base.copy_from_slice(&old.base);
        self.rest.copy_from_slice(&old.rest);
        self.landed.fill(false);
        (self.moving, self.kept) = (true, true);
        let inner = self.inner.iter_mut().flatten();
        let all = inner.zip(old.inner.iter_mut().flatten());
        all.for_each(|(new, old)| new.settle(old));
    }
}
