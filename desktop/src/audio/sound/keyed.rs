// SPDX-License-Identifier: GPL-3.0-or-later
//! Devices in the key of dynamics.
//!
//! Whatever follows the level of a signal has a place called Key. What it would
//! listen to, its own signal or a key from elsewhere, goes through the devices
//! there first, and only the device that holds them hears the result. Its own
//! sound never comes near them. The channel's own dynamics have no device of
//! their own, so a device called Channel key stands in the chain for them: what
//! comes out of its place is the key that the strip goes by.
//!
//! Devices take time. Without "Line up" that time delays the key alone, so the
//! gain follows a little later and nothing else in the song moves. With it the
//! sound waits for its key, and the device says how late it is, as with every
//! other latency.
//!
//! A device that is off, and a place with nothing in it, cost nothing and change
//! nothing.
use super::{
    hosted::{Moment, Scene},
    rounds::{Takes, Trip},
    *,
};
use crate::audio::BLOCK;

pub(super) const LINE_UP: Spec = lin("Line up", 0., 1., 0., Switch).fixed().later();
/// For devices that had no key to listen to before.
pub(super) const LISTEN: Spec = lin("SC listen", 0., 1., 0., Switch).later();
pub(super) const CHANNEL: &[Spec] = &[lin("SC listen", 0., 1., 0., Switch), LINE_UP];

/// The place of the devices that a key goes through.
pub fn place(kind: Kind) -> Option<usize> {
    kind.slots().iter().position(|s| *s == "Key")
}
/// Whether the sound waits for its key.
fn lined(m: &Module) -> bool {
    let at = m.kind.specs().iter().position(|s| *s == LINE_UP);
    at.and_then(|at| m.params.get(at)).is_some_and(|v| *v >= 0.5)
}
/// Everything that it was built from is as it was, apart from what its key goes
/// through and whether it waits for that.
pub(super) fn built_as(m: &Module, was: &Module) -> bool {
    let pairs = m.params.iter().zip(&was.params).enumerate();
    let specs = m.kind.specs();
    let same = |(i, (a, b)): (usize, (&f32, &f32))| {
        a == b || specs[i] == LINE_UP || !m.settled(i) && !was.settled(i)
    };
    m.params.len() == was.params.len() && { pairs }.all(same)
}
fn inside(m: &Module) -> &[Module] {
    place(m.kind).and_then(|n| m.chains.get(n)).map_or(&[], |c| c)
}
/// How long the sound waits in front of a device for its key.
pub(super) fn waits(m: &Module, rate: Rate) -> usize {
    if lined(m) { latency(inside(m), rate) } else { 0 }
}
/// How much later than all that is heard something in these devices may be.
pub(super) fn beyond(list: &[Module], rate: Rate) -> usize {
    let on = list.iter().filter(|m| m.on);
    let deep = |m: &Module| {
        let inner = m.chains.iter().map(|c| beyond(c, rate)).sum::<usize>();
        latency(inside(m), rate) - waits(m, rate) + inner
    };
    on.map(deep).sum()
}
impl Module {
    /// Whether there is a place in its key.
    pub fn minds_key(&self) -> bool {
        place(self.kind).is_some()
    }
    /// Whether the key goes through anything.
    pub(super) fn filters_key(&self) -> bool {
        inside(self).iter().any(|m| m.on)
    }
    /// By how many milliseconds the devices in its key delay that, and whether
    /// the sound waits for them. None without any.
    pub fn key_late(&self, rate: Rate) -> Option<(f64, bool)> {
        self.filters_key().then(|| {
            let late = latency(inside(self), rate);
            (late as f64 * 1000. / rate.f64(), lined(self))
        })
    }
    /// Whether "Line up" has nothing to wait for.
    pub(super) fn rests_lined(&self, n: usize) -> bool {
        let empty = || !inside(self).iter().any(|m| m.on && !m.off);
        self.kind.specs().get(n) == Some(&LINE_UP) && empty()
    }
}
impl Patch {
    /// Which device gives the strip its key, if any does: the first one in the
    /// chain of the channel itself that is on.
    pub fn strip_key(&self) -> Option<usize> {
        let mut on = self.modules.iter().filter(|m| m.on);
        let id = on.find(|m| m.kind == Kind::ChannelKey).filter(|_| self.enabled)?.id;
        self.index_of(id)
    }
}

/// What a device with others in its key needs for them.
pub(super) struct Side {
    /// The setting that takes a key from elsewhere, and its value for that.
    outside: Option<(usize, f32)>,
    always: bool,
    /// Latency of everything before the device.
    lag: usize,
    wait: Wait,
    pcm: Box<[f32]>,
    /// For whole blocks.
    takes: Option<Takes>,
}
impl Side {
    /// For a device `lag` frames late, if there is anything in its key.
    pub fn of(m: &Module, lag: usize, rate: Rate) -> Option<Box<Self>> {
        let mut on = inside(m).iter().filter(|m| m.on).peekable();
        on.peek()?;
        let trip = on.any(Module::hosts).then_some(Trip {
            early: 0,
            room: BLOCK,
            rate,
        });
        Some(Box::new(Self {
            outside: m.kind.key_setting(),
            always: m.kind == Kind::ChannelKey,
            lag,
            wait: Wait::new(waits(m, rate)),
            pcm: vec![0.; trip.map_or(TICK, |t| t.room) * 2].into(),
            takes: trip.map(|t| Takes::new(m.kind, t)),
        }))
    }
    /// The key as it comes, for the frames of `dry`.
    fn fill(&mut self, p: &[f32], dry: &[f32], from: usize, cue: &Cue) {
        let key = &mut self.pcm[from * 2..][..dry.len()];
        if self.always || self.outside.is_some_and(|(at, on)| kit::choice(p[at]) as f32 == on) {
            let cue = cue.behind(self.lag);
            for (i, k) in key.chunks_exact_mut(2).enumerate() {
                k.copy_from_slice(&cue.key(i));
            }
        } else {
            key.copy_from_slice(dry);
        }
    }
    /// Go on in the place of another one, whose devices have been taken along.
    pub fn follow(&mut self, old: &mut Self) {
        if self.wait.frames() == old.wait.frames() {
            self.wait.adopt(&mut old.wait, 0);
        }
    }
    /// What belongs to the place and not to the device comes back from `old`.
    pub fn settle(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.lag, &mut old.lag);
    }
    /// The key of these frames behind its devices.
    pub fn key(&self, i: usize) -> [f32; 2] {
        [self.pcm[i * 2], self.pcm[i * 2 + 1]]
    }
}
/// Lead over from what a device gives to its key, while that is asked for.
#[inline]
pub(super) fn hear(share: &mut f32, aim: f32, by: f32, f: &mut [f32], key: [f32; 2]) {
    if *share == aim && aim == 0. {
        return;
    }
    *share += (aim - *share) * by;
    if (aim - *share).abs() < 1e-5 {
        *share = aim;
    }
    for (y, k) in f.iter_mut().zip(key) {
        *y += (k - *y) * *share;
    }
}
/// A plug-in may give anything back, and a level that is no number never ends.
fn mend(key: &mut [f32]) {
    for x in key {
        *x = if x.is_finite() { flush(*x) } else { 0. };
    }
}

impl Proc {
    /// As `slotted`, for a device that hears its key behind others.
    pub(super) fn keyed(&mut self, dry: &Buf, buf: &mut [f32], at: usize, cue: &Cue) {
        let (Some(mut side), Some(n)) = (self.side.take(), place(self.kind)) else {
            return self.plain(dry, buf, at, cue, None);
        };
        side.fill(&self.to, &dry[..buf.len()], 0, cue);
        let key = &mut side.pcm[..buf.len()];
        self.inner[n].iter_mut().for_each(|p| p.run(key, at, cue));
        mend(key);
        side.wait.run(buf);
        self.plain(dry, buf, at, &cue.given(key), None);
        self.side = Some(side);
    }
}
impl Scene<'_> {
    /// As `Proc::keyed`, for a device with a plug-in in its key. That works on a
    /// whole block, so the settings of the device are gone through once for what
    /// it listens to and once for what it does.
    pub(super) fn keyed(
        &mut self,
        p: &mut Proc,
        buf: &mut [f32],
        dry: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        let (Some(mut side), Some(n)) = (p.side.take(), place(p.kind)) else {
            return Ok(());
        };
        let mut inner = std::mem::take(&mut p.inner);
        let mut dsp = std::mem::replace(&mut p.dsp, Dsp::Away(None));
        for i in 0..self.moments() {
            let m = self.moment(i);
            self.tick(p, &m);
            let (part, at) = (self.part(i), Self::phase(&m));
            let cue = self.cue(&m).tuned(p.own);
            side.fill(&p.to, &buf[part.clone()], part.start / 2, &cue);
            let Some(takes) = &mut side.takes else { continue };
            if let Dsp::Away(tick) = &mut p.dsp {
                tick.take().iter().for_each(|t| takes.tick(t));
            }
            let (from, to) = (&p.from, &p.to);
            takes.begin(&Ramp { from, to, at, rate: p.rate }, part.len() / 2);
        }
        let key = &mut side.pcm[..buf.len()];
        let done = self.chain(&mut inner[n], key, depth + 1);
        mend(key);
        std::mem::swap(&mut p.dsp, &mut dsp);
        side.wait.run(buf);
        for i in 0..self.moments() {
            let m: Moment = self.moment(i);
            let part = self.part(i);
            let take = side.takes.as_ref().and_then(|t| t.all().nth(i));
            let Some((take, ramp)) = take else { break };
            p.from.copy_from_slice(ramp.from);
            p.to.copy_from_slice(ramp.to);
            if let Some(t) = &take.tick {
                match &mut p.dsp {
                    Dsp::Fx(fx) => fx.tick(&p.to, t),
                    Dsp::Device(device) => device.tick(&p.to, t),
                    _ => {}
                }
            }
            let (x, y) = (&mut dry[part.clone()], &mut buf[part.clone()]);
            let mut come: Buf = [0.; TICK * 2];
            come[..x.len()].copy_from_slice(x);
            let key = &side.pcm[part];
            p.plain(&come, y, take.at, &self.cue(&m).given(key), None);
            p.blend(y, x, take.at);
            p.shown(y, |i| [key[i * 2], key[i * 2 + 1]]);
        }
        if let Some(takes) = &mut side.takes {
            takes.clear();
        }
        (p.inner, p.side) = (inner, Some(side));
        done
    }
}

/// Stands in the chain of a channel and gives its strip the key.
pub(super) struct ChannelKey {
    /// What came by since the strip took it: the key, and how far it is heard in
    /// place of the channel. There is room for two blocks, and the last one of
    /// them always stays.
    key: Box<[f32]>,
    share: Box<[f32]>,
    len: usize,
    heard: f32,
    fresh: bool,
}
impl ChannelKey {
    pub fn new() -> Self {
        let room = || vec![0.; BLOCK * 4].into();
        Self {
            key: room(),
            share: room(),
            len: 0,
            heard: 0.,
            fresh: true,
        }
    }
    /// The last `frames`, or as many as a block has. What did not come by is
    /// silent.
    fn take(&mut self, frames: usize) -> [&[f32]; 2] {
        let (want, had) = (frames.min(BLOCK) * 2, self.len);
        if had < want {
            for x in [&mut self.key, &mut self.share] {
                x.copy_within(..had, want - had);
                x[..want - had].fill(0.);
            }
        }
        self.len = 0;
        let end = had.max(want);
        [&self.key[end - want..end], &self.share[end - want..end]]
    }
}
impl Device for ChannelKey {
    fn tick(&mut self, _: &[f32], _: &Tick) {}
    fn run(&mut self, p: &Ramp, buf: &mut [f32], cue: &Cue) {
        let len = buf.len();
        if self.len + len > self.key.len() {
            let from = self.len - BLOCK * 2;
            self.key.copy_within(from..self.len, 0);
            self.share.copy_within(from..self.len, 0);
            self.len = BLOCK * 2;
        }
        let aim = f32::from(kit::on(p.to[0]));
        let glide = if self.fresh { 1. } else { pole(p.rate, 8.) };
        self.fresh = false;
        let to = self.len..self.len + len;
        let frames = self.key[to.clone()].chunks_exact_mut(2);
        let frames = frames.zip(self.share[to].chunks_exact_mut(2));
        for (i, (key, share)) in frames.enumerate() {
            self.heard += (aim - self.heard) * glide;
            if (aim - self.heard).abs() < 1e-5 {
                self.heard = aim;
            }
            key.copy_from_slice(&cue.through(i).unwrap_or_else(|| cue.key(i)));
            share.fill(self.heard);
        }
        self.len += len;
    }
    fn strip_key(&mut self) -> Option<&mut Self> {
        Some(self)
    }
}
impl Rack {
    /// Latency behind the device that gives the strip its key. None without one.
    pub(in crate::audio) fn strip_key(&self) -> Option<usize> {
        let patch = self.made.as_ref()?;
        let m = patch.module(patch.strip_key()?)?;
        let at = patch.modules.iter().position(|o| o.id == m.id)?;
        Some(latency(&patch.modules[at + 1..], self.rate))
    }
    /// That key for the last frames, and how far it is heard in place of the
    /// channel.
    pub(in crate::audio) fn take_strip_key(&mut self, frames: usize) -> Option<[&[f32]; 2]> {
        let p = self.modules.iter_mut().find(|p| p.kind == Kind::ChannelKey)?;
        match &mut p.dsp {
            Dsp::Device(device) => Some(device.strip_key()?.take(frames)),
            _ => None,
        }
    }
}
