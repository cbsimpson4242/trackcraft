// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices go on when the mix is made again while it plays: tails ring out,
//! repeats and sweeps stay where they are, and what follows the level does not
//! begin anew. A rack for the same sound goes on as a whole. In one that was
//! changed, each device that is still there goes on with all that is inside of it,
//! also where a hand has moved its settings. A delay that was changed, or has
//! other devices in its places now, keeps its tape and what moves along it. Only
//! what is new begins with nothing, and what it hears first comes in softly.
//!
//! All of this is worked out between two blocks, without memory of its own.
use super::{
    super::{io::bay, BLOCK},
    hosted::Slot,
    *,
};
use trackcraft_native::glide::rounded;

/// Whether it has to go on even where plug-ins are beside it, as it repeats what
/// it heard or runs free. Of the reverbs, those with devices in their loop do, and
/// so does what has devices in its key.
fn goes_on(m: &Module) -> bool {
    rounds::loops(m.kind)
        || fx::pace::free(m)
        || rounds::roams(m.kind) && m.held()
        || m.filters_key()
}
/// It speaks to something outside of the program, or has its sound from there,
/// which is connected anew with every mix.
fn outside(m: &Module) -> bool {
    m.hosted.is_some()
        || matches!(m.kind, Kind::Plugin | Kind::Receiver)
        || bay::hardware(m.kind)
        || volts::plugged(m)
        || midi_out::sends(m.kind)
}
/// What comes into a rack while it changes, from one gain to another.
pub(super) struct Brim {
    gains: [f32; 2],
    gone: usize,
    frames: usize,
}
impl Brim {
    pub fn new(gains: [f32; 2], frames: usize) -> Self {
        Self { gains, gone: 0, frames }
    }
    fn gain(&self, i: usize) -> f32 {
        let [from, to] = self.gains;
        rounded(from + (to - from) * (self.gone + i + 1).min(self.frames) as f32 / self.frames as f32)
    }
    /// A device that comes hears what comes in from its first frame on, but
    /// softly, as an echo or a room would say a step again. `plain` is what it
    /// adds something to.
    pub fn before(&self, buf: &mut [f32], plain: &mut [f32]) {
        plain.copy_from_slice(buf);
        if self.gains[1] > self.gains[0] {
            for (i, f) in buf.chunks_exact_mut(2).enumerate() {
                f.iter_mut().for_each(|x| *x *= self.gain(i));
            }
        }
    }
    /// What it makes of that is heard as far as it is there. One that changes
    /// nothing is not heard at all. None once it is there as a whole.
    pub fn behind(mut self, buf: &mut [f32], plain: &[f32]) -> Option<Self> {
        let comes = self.gains[1] > self.gains[0];
        for (i, (f, d)) in buf.chunks_exact_mut(2).zip(plain.chunks_exact(2)).enumerate() {
            let gain = self.gain(i);
            for (y, x) in f.iter_mut().zip(d) {
                *y = match comes {
                    true => x + (*y - x * gain) * (4. * gain).min(1.),
                    false => x + (*y - x) * gain,
                };
            }
        }
        self.gone = (self.gone + buf.len() / 2).min(self.frames);
        (!comes || self.gone < self.frames).then_some(self)
    }
    pub fn run(&mut self, buf: &mut [f32]) {
        for (i, f) in buf.chunks_exact_mut(2).enumerate() {
            f.iter_mut().for_each(|x| *x *= self.gain(i));
        }
        self.gone = (self.gone + buf.len() / 2).min(self.frames);
    }
}
impl Module {
    /// Whether it is another one with at most some settings moved, and none that
    /// a device is built from.
    fn turned(&self, was: &Self) -> bool {
        let Self { id, on, kind, params, routing, chains, impulse, hosted, off, port, tap, name: _, tuning } = self;
        let settled = |i: usize| self.settled(i) || was.settled(i);
        let mut pairs = params.iter().zip(&was.params).enumerate();
        (id, on, kind, routing, off) == (&was.id, &was.on, &was.kind, &was.routing, &was.off)
            && params.len() == was.params.len()
            && pairs.all(|(i, (a, b))| a == b || !settled(i))
            && (chains, impulse, hosted) == (&was.chains, &was.impulse, &was.hosted)
            && (port, tap, tuning) == (&was.port, &was.tap, &was.tuning)
    }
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
    /// Go on in front of a run-up, which is not to be heard again by what has
    /// heard it.
    pub(super) fn resume_ahead(&mut self, old: &mut Self) {
        let alone = self.key.is_none() && self.ears.is_empty();
        if self.rate != old.rate {
            return;
        }
        let same = self.latency == old.latency;
        if alone && same && self.as_it_was(old) && self.resume(old) {
            self.resumed = true;
            return;
        }
        if self.hosted.is_some() || old.hosted.is_some() {
            return;
        }
        // Where anything late is new, the run-up is there for it. What goes on
        // hears those few frames twice, but a tape would keep them.
        let skips = alone && same && self.steady(old);
        self.keep_devices(old, skips);
        self.resumed = skips;
    }
    /// It is for the same sound, and may go on as a whole.
    pub(in crate::audio) fn as_it_was(&self, old: &Self) -> bool {
        let Some(made) = &self.made else { return false };
        // A plug-in that hears its last frames twice would have them twice in all
        // that it holds, and a fade around its restart would be there too soon.
        let plain = !self.outboard && !self.writes;
        self.made == old.made && (plain || made.repeats()) && self.same_hosts(old)
    }
    /// Whether everything in it that is late goes on.
    fn steady(&self, old: &Self) -> bool {
        fn all(rate: Rate, list: &[Module], before: &Patch) -> bool {
            list.iter().filter(|m| m.on).all(|m| {
                let was = before.index_of(m.id).and_then(|i| before.module(i));
                m.latency_at(rate) == 0 || was.is_some_and(|w| m == w || !goes_on(m) && m.turned(w))
            })
        }
        let Some((made, before)) = self.made.as_ref().zip(old.made.as_ref()) else {
            return false;
        };
        all(self.rate, &made.modules, before)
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
    /// Take everything along that both racks have. `tapes` tells that what comes
    /// in next follows on what the delays heard last.
    pub(in crate::audio) fn keep_devices(&mut self, old: &mut Self, tapes: bool) {
        let Some(made) = self.made.take() else {
            return;
        };
        fresh(&made.modules, old.made.as_deref(), &mut |id| {
            if let Some(p) = self.modules.iter_mut().find_map(|p| p.find(id)) {
                p.seam = Some(Brim::new([0., 1.], BLOCK));
            }
        });
        let Some(before) = old.made.take() else {
            self.made = Some(made);
            return;
        };
        if self.rate == old.rate {
            let plain = self.hosted.is_none() && old.hosted.is_none();
            if plain {
                self.keep_place(old);
            }
            self.keep_list(old, &made.modules, &before, (plain, tapes));
            self.retime();
        }
        (self.made, old.made) = (Some(made), Some(before));
    }
    /// In the next block, every device that `new` has no more goes. True if there
    /// is any.
    pub(in crate::audio) fn part(&mut self, new: &Self) -> bool {
        let Some(made) = self.made.take() else {
            return false;
        };
        let mut any = false;
        fresh(&made.modules, new.made.as_deref(), &mut |id| {
            if let Some(p) = self.modules.iter_mut().find_map(|p| p.find(id)) {
                p.seam = Some(Brim::new([1., 0.], BLOCK));
                any = true;
            }
        });
        self.made = Some(made);
        any
    }
    /// What the devices ask for goes on as well: where the song is, how loud it
    /// was lately and the notes.
    fn keep_place(&mut self, old: &mut Self) {
        let next = old.next.unwrap_or(0);
        for n in &mut self.near {
            if let Some(was) = old.near.iter_mut().find(|o| o.line.param == n.line.param) {
                n.go_on(was, next);
            }
        }
        std::mem::swap(&mut self.past, &mut old.past);
        (self.envelope, self.next, self.changed) = (old.envelope, old.next, true);
        if self.trail.len() == old.trail.len() {
            std::mem::swap(&mut self.trail, &mut old.trail);
            self.ticks = old.ticks;
        } else {
            self.trail.fill((self.envelope, self.macros));
        }
        if self.notes.full.is_some() == old.notes.full.is_some() {
            std::mem::swap(&mut self.notes, &mut old.notes);
            self.notes.go_on();
        }
    }
    fn keep_list(&mut self, old: &mut Self, list: &[Module], before: &Patch, how: (bool, bool)) {
        let (plain, tapes) = how;
        for m in list.iter().filter(|m| m.on) {
            let was = before.index_of(m.id).and_then(|i| before.module(i));
            let may = match goes_on(m) || was.is_some_and(|w| w.kind == m.kind && goes_on(w)) {
                true => tapes || !rounds::loops(m.kind),
                false => plain && !outside(m),
            };
            let was = was.filter(|w| may && w.kind == m.kind && w.on);
            if was.is_some_and(|was| self.keep(old, m, was)) {
                continue;
            }
            for c in &m.chains {
                self.keep_list(old, c, before, how);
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
        // What is on a tape belongs to its frames.
        let tape = rounds::loops(m.kind);
        if tape && new.lag != old.lag {
            return false;
        }
        let same = m == was || !tape && m.turned(was);
        if same && hosts(m, &mut slots, &mut |a, b| a.like(b)) {
            new.go_on(old);
            hosts(m, &mut slots, &mut |a, b| {
                a.go_on(b);
                true
            });
            return true;
        }
        match (&mut new.dsp, &mut old.dsp) {
            // The room of a reverb stays, whatever comes into its places or goes.
            _ if !goes_on(m) && !rounds::roams(m.kind) && !m.minds_key() => return false,
            // What follows a level goes on from where it is, with another key.
            (a, b) if m.minds_key() => {
                if !keyed::built_as(m, was) {
                    return false;
                }
                std::mem::swap(a, b);
                new.wait.adopt(&mut old.wait, 0);
                if let (Some(new), Some(old)) = (&mut new.side, &mut old.side) {
                    new.follow(old);
                }
            }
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
    /// What comes in goes from one gain to another in so many frames, so that
    /// no device hears a step. It ends with the block.
    pub(in crate::audio) fn brim(&mut self, gains: Option<([f32; 2], usize)>) {
        self.brim = gains.map(|(gains, frames)| Brim::new(gains, frames));
    }
}
/// Every device that plays here and not in the other patch. What is inside of one
/// comes and goes with it.
fn fresh(list: &[Module], other: Option<&Patch>, f: &mut dyn FnMut(u16)) {
    for m in list.iter().filter(|m| m.on) {
        let was = other.and_then(|p| p.module(p.index_of(m.id)?));
        if was.is_some_and(|w| w.on && w.kind == m.kind) {
            m.chains.iter().for_each(|c| fresh(c, other, f));
        } else {
            f(m.id);
        }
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
        std::mem::swap(&mut self.lag, &mut old.lag);
        std::mem::swap(&mut self.mods, &mut old.mods);
        std::mem::swap(&mut self.tap, &mut old.tap);
        std::mem::swap(&mut self.over, &mut old.over);
        std::mem::swap(&mut self.ear, &mut old.ear);
        if let (Some(new), Some(old)) = (&mut self.side, &mut old.side) {
            new.settle(old);
        }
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
/// Whether something outside of the program plays a part in this sound.
#[cfg(test)]
pub(in crate::audio) fn beyond(p: &Patch) -> bool {
    outboard::any(p) || midi_out::any(p) || p.modules.iter().any(outside)
}
