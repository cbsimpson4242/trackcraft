// SPDX-License-Identifier: GPL-3.0-or-later
//! Hosted plug-ins as devices of the rack.
//!
//! The rack works in ticks of sixteen frames, which would mean a trip to the
//! plug-in's process and back for each of them. A rack with a plug-in in it runs
//! device by device instead, each over the whole block, and does so inside of
//! splits as well. Every device still gets its ticks with the very same numbers,
//! so it sounds the same either way. Racks without plug-ins never come here.
//!
//! A plug-in's latency is rounded up to whole ticks like that of any device.
use super::{
    kit::{on, whole},
    link::Cue,
    overheard::Over,
    *,
};
use crate::audio::plugins::{sides::Sides, Feed, Host, Midi, Plugin};
use crate::session::Section;
use anyhow::Context;

const LEVEL: usize = 0;
const SHARE: usize = 1;
pub(super) const RECEIVER: &[Spec] = &[
    lin("Level", -60., 24., 0., Unit::Db),
    lin("Mix", 0., 1., 0.5, Unit::Percent),
];
/// How much of what comes in is heard, and of the other sound. In the middle of
/// the mix it is all of both.
fn shares(level: f32, mix: f32) -> [f32; 2] {
    let gain = if level > -60. {
        10f32.xpowf(level / 20.)
    } else {
        0.
    };
    [(2. - 2. * mix).min(1.), (2. * mix).min(1.) * gain]
}

/// Longest stretch processed at once.
const MOST: usize = crate::audio::BLOCK;
/// Notes on their way to plug-ins that are behind a latency.
const NOTES: usize = 4096;
/// Most chains that a device has side by side.
const ROOMS: usize = spectral::MOST;

impl Module {
    /// A device made from a plug-in.
    pub fn host(plugin: Plugin) -> Self {
        Self {
            hosted: Some(Box::new(plugin)),
            ..Self::new(Kind::Plugin)
        }
    }
    /// What to call it on screen.
    pub fn title(&self) -> String {
        if !self.name.is_empty() {
            return self.name.clone();
        }
        match &self.hosted {
            Some(p) => p.name(),
            None => self.kind.name().into(),
        }
    }
    /// Whether it or a device inside of it is a plug-in, a receiver or
    /// hardware, which only work on whole blocks.
    pub(super) fn hosts(&self) -> bool {
        self.hosted.is_some()
            || self.kind == Kind::Receiver
            || crate::audio::io::bay::hardware(self.kind)
            || self.chains.iter().flatten().any(Self::hosts)
    }
}
pub(super) fn valid(m: &Module) -> bool {
    m.hosted.is_some() == (m.kind == Kind::Plugin)
        && m.tap
            .is_none_or(|t| t.valid() && (m.kind == Kind::Receiver || m.kind.takes_key()))
        && m.hosted.as_ref().is_none_or(|p| p.valid())
}

/// One plug-in of the rack.
pub(super) struct Slot {
    pub id: u16,
    host: Host,
    /// Fills its latency up to a whole tick.
    pad: Wait,
    /// Latency of what comes before it, and of all that and of the waits
    /// around the rack.
    lag: usize,
    behind: usize,
    /// Which of the rings it listens to.
    /// Its side inputs with a source, and where in the rack that is.
    ears: Vec<(u8, usize)>,
    hears: bool,
    /// The timeline frame and the tempo section it expects next.
    next: Option<(u64, u64)>,
}
impl Slot {
    /// Whether it has the same curves as another one.
    pub fn like(&mut self, other: &mut Self) -> bool {
        let mut same = self.ears == other.ears;
        let mut left = 0i64;
        self.host.visit(&mut |new| {
            let mut found = false;
            other.host.visit(&mut |l| found |= l.param == new.param);
            same &= found;
            left += 1;
        });
        other.host.visit(&mut |_| left -= 1);
        same && left == 0
    }
    /// Go on with the running plug-in of another one, and the own curves.
    pub fn go_on(&mut self, old: &mut Self) {
        std::mem::swap(&mut self.host, &mut old.host);
        std::mem::swap(&mut self.pad, &mut old.pad);
        std::mem::swap(&mut self.next, &mut old.next);
        self.host.visit(&mut |l| {
            old.host.visit(&mut |new| {
                if new.param == l.param {
                    follow(new, [&mut *l]);
                    std::mem::swap(new, l);
                }
            });
        });
    }
}
/// One tick, or the part of it that lies in this block.
#[derive(Clone, Copy)]
pub(super) struct Moment {
    /// Timeline frame, and position in the block.
    at: u64,
    pub from: usize,
    pub frames: usize,
    /// A new tick begins here.
    fresh: bool,
    snap: bool,
    jumped: bool,
    pos: u64,
    ticks: usize,
    envelope: f32,
    macros: [f32; 4],
}
/// What the plug-ins of a rack need besides what every device has.
pub(super) struct Desk {
    pub slots: Vec<Slot>,
    moments: Vec<Moment>,
    /// Tempo sections that came by lately.
    sections: Vec<Section>,
    notes: Vec<(u64, [u8; 3])>,
    midi: Vec<Midi>,
    side: Box<[f32]>,
    /// Buffers of splits, by depth and chain.
    room: Vec<Box<[f32]>>,
}
impl Desk {
    /// Start the plug-ins of a patch that are switched on. Returns the patch as
    /// they turned out, with the latency that they have now.
    #[allow(clippy::type_complexity)]
    pub fn open(patch: &Patch, rate: Rate) -> Result<(Option<Box<Self>>, Option<Patch>)> {
        if !patch.enabled || !patch.modules.iter().any(Module::hosts) {
            return Ok((None, None));
        }
        let mut patch = patch.clone();
        let mut slots = vec![];
        open(&mut patch.modules, &mut |id, plugin| {
            let host = Host::for_mix(plugin, 0, rate)?;
            anyhow::ensure!(
                host.latency() <= rate.hz() * 2,
                "Plugin latency exceeds two seconds"
            );
            let has = host.has().clone();
            let late = has.latency as usize;
            plugin.note_at(has, rate);
            slots.push(Slot {
                id,
                hears: plugin.has().hears,
                host,
                pad: Wait::new(whole(late) - late),
                lag: 0,
                behind: 0,
                ears: vec![],
                next: None,
            });
            Ok(())
        })?;
        let ears = ear::list(&patch);
        for s in &mut slots {
            let plugin = patch.index_of(s.id).and_then(|i| patch.module(i));
            let plugin = plugin.and_then(|m| m.hosted.as_deref());
            let heard = plugin.into_iter().flat_map(|p| p.ears());
            let place = |(at, e)| Some((at as u8, ears.iter().position(|x| *x == e)?));
            s.ears = heard.filter_map(place).collect();
        }
        lags(&patch.modules, 0, rate, &mut |id, lag| {
            for s in slots.iter_mut().filter(|s| s.id == id) {
                (s.lag, s.behind) = (lag, lag);
            }
        });
        let most = slots.iter().map(|s| s.ears.len()).max().unwrap_or(0);
        let desk = Self {
            slots,
            moments: Vec::with_capacity(MOST / TICK + 2),
            sections: Vec::with_capacity(16),
            notes: Vec::with_capacity(NOTES),
            midi: Vec::with_capacity(NOTES),
            side: vec![0.; MOST * 2 * most].into(),
            room: (0..MAX_DEPTH * (ROOMS + 1))
                .map(|_| vec![0.; MOST * 2].into())
                .collect(),
        };
        Ok((Some(Box::new(desk)), Some(patch)))
    }
    pub fn visit(&mut self, f: Visit) {
        self.slots.iter_mut().for_each(|s| s.host.visit(f));
    }
    pub fn retime(&mut self, late: usize) {
        for s in &mut self.slots {
            s.behind = late + s.lag;
            let behind = s.behind;
            s.host.visit(&mut |l| l.behind(behind));
        }
    }
    pub fn section(&mut self, s: Section) {
        if self.sections.last().is_some_and(|x| x.frame == s.frame) {
            return;
        }
        self.sections.retain(|x| x.frame != s.frame);
        if self.sections.len() == 16 {
            self.sections.remove(0);
        }
        self.sections.push(s);
    }
    /// Notes of the track in the frames that come next.
    pub fn play(&mut self, now: u64, events: &[(u16, u8, u8)]) {
        if !self.slots.iter().any(|s| s.hears) {
            return;
        }
        for &(at, key, velocity) in events {
            if self.notes.len() < NOTES {
                let status = if velocity > 0 { 0x90 } else { 0x80 };
                self.notes.push((now + at as u64, [status, key, velocity]));
            }
        }
    }
}
type Opener<'a> = &'a mut dyn FnMut(u16, &mut Plugin) -> Result<()>;
fn open(list: &mut [Module], f: Opener) -> Result<()> {
    for m in list.iter_mut().filter(|m| m.on) {
        if let Some(plugin) = m.hosted.as_deref_mut() {
            f(m.id, plugin)?;
        }
        for c in &mut m.chains {
            open(c, f)?;
        }
    }
    Ok(())
}
/// The latency ahead of every module, as `Proc::chain` has it.
fn lags(list: &[Module], mut lag: usize, rate: Rate, f: &mut dyn FnMut(u16, usize)) {
    for m in list.iter().filter(|m| m.on) {
        f(m.id, lag);
        if m.kind.layered() {
            for l in m.chains.iter().flatten() {
                lags(std::slice::from_ref(l), lag, rate, f);
            }
        } else {
            for (n, c) in m.chains.iter().enumerate() {
                lags(c, nest::ahead(m, n, lag, rate), rate, f);
            }
        }
        lag += m.latency_at(rate);
    }
}

impl Proc {
    pub(super) fn hosts(&self) -> bool {
        matches!(self.dsp, Dsp::Plugin) || self.inner.iter().flatten().any(Self::hosts)
    }
    /// What `run` does behind the device itself, for the frames of one tick.
    pub(super) fn blend(&mut self, buf: &mut [f32], dry: &mut [f32], at: usize) {
        self.wait.run(dry);
        let (from, to) = (self.from[0], self.to[0]);
        // A plug-in has its key in its place already, and that is heard alone.
        let heard = match (&self.over, &self.dsp) {
            (Some(over), Dsp::Plugin) if self.kind == Kind::Plugin => over.share(),
            _ => 0.,
        };
        if self.kind == Kind::Convolver && on(self.to[impulse::KEEP]) {
            // It was given no more than its part, which is added to the rest.
            buf.iter_mut().zip(&*dry).for_each(|(y, x)| *y += x);
        } else if self.kind.mixes() && (from < 1. || to < 1.) {
            let frames = buf.chunks_exact_mut(2).zip(dry.chunks_exact(2));
            for (i, (f, d)) in frames.enumerate() {
                let mix = from + (to - from) * ((at + i + 1) as f32 / TICK as f32);
                let mix = mix + (1. - mix) * heard;
                for (y, x) in f.iter_mut().zip(d) {
                    *y = x + (*y - x) * mix;
                }
            }
        }
        for x in buf.iter_mut() {
            *x = x.clamp(-RAIL, RAIL);
        }
        if let Some(tap) = &self.tap {
            tap.write(dry, buf);
            if let Dsp::Split(d, _) = &self.dsp {
                let hits = d.spectral.as_ref().and_then(|s| s.hits.as_ref());
                hits.into_iter().for_each(|h| h.show(tap));
            }
        }
    }
}

/// The state of a rack that its devices look at, moved to one of the moments.
pub(super) struct Scene<'a> {
    rack: &'a mut Rack,
    desk: &'a mut Desk,
    /// Where the rings of the rack stood as the block began.
    key: usize,
    notes: u64,
}
impl Scene<'_> {
    pub fn moments(&self) -> usize {
        self.desk.moments.len()
    }
    pub fn moment(&self, i: usize) -> Moment {
        self.desk.moments[i]
    }
    /// Where its samples are in the block.
    pub fn part(&self, i: usize) -> std::ops::Range<usize> {
        let m = &self.desk.moments[i];
        m.from * 2..(m.from + m.frames) * 2
    }
    /// Room for one chain of a container at this depth.
    pub fn borrow(&mut self, depth: usize) -> Box<[f32]> {
        std::mem::take(&mut self.desk.room[depth * (ROOMS + 1) + ROOMS])
    }
    pub fn give_back(&mut self, depth: usize, room: Box<[f32]>) {
        self.desk.room[depth * (ROOMS + 1) + ROOMS] = room;
    }
    pub fn tick(&mut self, p: &mut Proc, m: &Moment) {
        if !m.fresh {
            return;
        }
        let r = &mut *self.rack;
        (r.envelope, r.macros, r.ticks) = (m.envelope, m.macros, m.ticks);
        r.past.pos = m.pos;
        let tick = r.tick(0, m.snap, m.jumped);
        let r = &*r;
        p.tick(m.at, &tick, &|lag| r.tick(lag, m.snap, m.jumped));
    }
    pub fn phase(m: &Moment) -> usize {
        (m.at % TICK as u64) as usize
    }
    pub fn cue(&mut self, m: &Moment) -> Cue<'_> {
        if let Some(key) = &mut self.rack.key {
            key.stand(self.key.wrapping_add(m.from));
        }
        self.rack.notes.stand(self.notes + m.from as u64);
        self.rack.past.pos = m.pos;
        let late = self.rack.late + self.rack.held.frames();
        Cue::new(self.rack.key.as_deref(), &self.rack.notes)
            .with(&self.rack.ears, m.from)
            .along(&self.rack.past, late)
    }
    /// One device after another over the whole block.
    pub fn chain(&mut self, list: &mut [Proc], buf: &mut [f32], depth: usize) -> Result<()> {
        for p in list {
            if !p.hosts() {
                for i in 0..self.desk.moments.len() {
                    let m = self.desk.moments[i];
                    self.tick(p, &m);
                    let part = &mut buf[m.from * 2..(m.from + m.frames) * 2];
                    p.run(part, Self::phase(&m), &self.cue(&m));
                }
                continue;
            }
            match p.seam.take() {
                None => self.house(p, buf, depth)?,
                Some(seam) => {
                    let mut plain = [0f32; MOST * 2];
                    let plain = &mut plain[..buf.len()];
                    seam.before(buf, plain);
                    self.house(p, buf, depth)?;
                    p.seam = seam.behind(buf, plain);
                }
            }
        }
        Ok(())
    }
    /// One that is a plug-in, or has any inside of it.
    fn house(&mut self, p: &mut Proc, buf: &mut [f32], depth: usize) -> Result<()> {
        let mut dry = [0f32; MOST * 2];
        let dry = &mut dry[..buf.len()];
        dry.copy_from_slice(buf);
        if p.kind == Kind::Receiver {
            self.receive(p, buf, dry);
            return Ok(());
        }
        if matches!(p.dsp, Dsp::Plugin) {
            self.host(p.id, buf, &mut p.over)?;
            for i in 0..self.desk.moments.len() {
                let m = self.desk.moments[i];
                self.tick(p, &m);
                let part = m.from * 2..(m.from + m.frames) * 2;
                p.blend(&mut buf[part.clone()], &mut dry[part], Self::phase(&m));
            }
            return Ok(());
        }
        match &p.dsp {
            Dsp::Nest(_) => self.nest(p, buf, dry, depth),
            Dsp::Split(..) => self.split(p, buf, dry, depth),
            _ => self.slots(p, buf, dry, depth),
        }
    }
    /// As the split of `Proc::run`, with whole blocks for its chains.
    fn split(
        &mut self,
        p: &mut Proc,
        buf: &mut [f32],
        dry: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        let first = depth * (ROOMS + 1);
        // The devices inside get their ticks when it is their turn.
        let mut chains = std::mem::take(&mut p.inner);
        let count = chains.len();
        let mut feeds: [Box<[f32]>; ROOMS] =
            std::array::from_fn(|n| std::mem::take(&mut self.desk.room[first + n]));
        let mut ramps = [([0f32; 2], 0usize); MOST / TICK + 2];
        for i in 0..self.desk.moments.len() {
            let m = self.desk.moments[i];
            self.tick(p, &m);
            ramps[i] = ([p.from[0], p.to[0]], Self::phase(&m));
            let part = m.from * 2..(m.from + m.frames) * 2;
            let x = &dry[part.clone()];
            let Dsp::Split(divider, routing) = &mut p.dsp else {
                continue;
            };
            let mut parts = [[0.; TICK * 2]; spectral::MOST];
            if let Some(s) = &mut divider.spectral {
                s.run(&p.to, &buf[part.clone()], &mut parts);
                for (feed, y) in feeds.iter_mut().zip(&parts).take(count) {
                    feed[part.clone()].copy_from_slice(&y[..x.len()]);
                }
                continue;
            }
            if let Some(bands) = &mut divider.bands {
                for (i, f) in x.chunks_exact(2).enumerate() {
                    let at = m.from * 2 + i * 2;
                    for (feed, y) in feeds.iter_mut().zip(bands.run([f[0], f[1]])).take(count) {
                        feed[at..at + 2].copy_from_slice(&y);
                    }
                }
                bands.rest();
                continue;
            }
            let mut low: Buf = [0.; TICK * 2];
            if *routing == Routing::Bands {
                for (i, x) in x.iter().enumerate() {
                    low[i] = divider.low.run(i % 2, *x);
                }
            }
            let share = 1. / count as f32;
            for (n, feed) in feeds.iter_mut().enumerate().take(count) {
                for (i, y) in feed[part.clone()].iter_mut().enumerate() {
                    *y = match (*routing, n) {
                        (Routing::Parallel, _) => x[i] * share,
                        (Routing::MidSide, 0) => (x[i] + x[i ^ 1]) * 0.5,
                        (Routing::MidSide, _) => (x[i] - x[i ^ 1]) * 0.5,
                        (Routing::LeftRight, _) if i % 2 == n => x[i],
                        (Routing::LeftRight, _) => 0.,
                        (Routing::Bands, 0) => low[i],
                        (Routing::Bands, _) => x[i] - low[i],
                    };
                }
            }
        }
        buf.fill(0.);
        let mut done = Ok(());
        if let Dsp::Split(divider, _) = &mut p.dsp {
            for (n, chain) in chains.iter_mut().enumerate() {
                let feed = &mut feeds[n][..buf.len()];
                done = done.and_then(|_| self.chain(chain, feed, depth + 1));
                divider.waits[n].run(feed);
                for (y, x) in buf.iter_mut().zip(&*feed) {
                    *y += *x;
                }
            }
        }
        p.inner = chains;
        for (n, feed) in feeds.into_iter().enumerate() {
            self.desk.room[first + n] = feed;
        }
        done?;
        let last = (p.from[0], p.to[0]);
        for i in 0..self.desk.moments.len() {
            let m = self.desk.moments[i];
            let ([a, b], phase) = ramps[i];
            (p.from[0], p.to[0]) = (a, b);
            let part = m.from * 2..(m.from + m.frames) * 2;
            p.blend(&mut buf[part.clone()], &mut dry[part], phase);
        }
        (p.from[0], p.to[0]) = last;
        Ok(())
    }
    /// Another track beside what comes in.
    fn receive(&mut self, p: &mut Proc, buf: &mut [f32], dry: &mut [f32]) {
        for i in 0..self.desk.moments.len() {
            let m = self.desk.moments[i];
            self.tick(p, &m);
            let mut other: Buf = [0.; TICK * 2];
            let part = m.from * 2..(m.from + m.frames) * 2;
            if let Some(ear) = p.own.and_then(|n| self.rack.ears.get(n)) {
                ear.ring.read(m.from, p.lag, &mut other[..part.len()]);
            }
            let [from, to] = [&p.from, &p.to].map(|v| shares(v[LEVEL], v[SHARE]));
            let frames = buf[part.clone()].chunks_exact_mut(2);
            for (k, (y, x)) in frames.zip(other.chunks_exact(2)).enumerate() {
                let t = (Self::phase(&m) + k + 1) as f32 / TICK as f32;
                let [own, share] = [0, 1].map(|n| from[n] + (to[n] - from[n]) * t);
                y[0] = y[0] * own + x[0] * share;
                y[1] = y[1] * own + x[1] * share;
            }
            p.blend(&mut buf[part.clone()], &mut dry[part.clone()], Self::phase(&m));
            if let Some(over) = &mut p.over {
                over.run(self.rack.rate, &mut buf[part], |k| [other[k * 2], other[k * 2 + 1]]);
            }
        }
    }
    /// The block of one plug-in, in as many parts as its place in the song has.
    fn host(&mut self, id: u16, buf: &mut [f32], over: &mut Option<Over>) -> Result<()> {
        let Desk {
            slots,
            moments,
            sections,
            notes,
            midi,
            side,
            ..
        } = &mut *self.desk;
        let slot = slots.iter_mut().find(|s| s.id == id);
        let slot = slot.context("Missing plug-in")?;
        let (first, last) = (moments[0], moments[moments.len() - 1]);
        let base = first.pos;
        let total = last.from + last.frames;
        let mut from = 0;
        while from < total {
            let pos = base + from as u64;
            let (here, room) = self.rack.past.span(pos, slot.behind);
            let mut n = room.min((total - from) as u64) as usize;
            let known = sections.iter().filter(|s| s.frame <= here && here < s.end);
            let section = known.max_by_key(|s| s.frame).or(sections.last());
            if let Some(&s) = section {
                n = n.min(s.end.saturating_sub(here).max(1) as usize);
                let now = first.at + from as u64;
                if slot.next != Some((here, s.frame)) {
                    let begins = slot.next.is_none() && slot.host.fresh();
                    slot.host.moved(now, here, s, begins)?;
                }
                slot.next = Some((here + n as u64, s.frame));
            }
            midi.clear();
            if slot.hears {
                let start = pos as i64 - slot.behind as i64;
                for (at, data) in notes.iter() {
                    let at = *at as i64 - start;
                    if (0..n as i64).contains(&at) {
                        let at = at as u16;
                        midi.push(Midi { at, data: *data });
                    }
                }
            }
            let part = from * 2..(from + n) * 2;
            // The keys are in step with what comes into the rack.
            let mut which = 0;
            for (&(at, i), side) in slot.ears.iter().zip(side.chunks_exact_mut(n * 2)) {
                self.rack.ears[i].ring.read(from, slot.lag, side);
                which |= 1 << at;
            }
            let sides = Sides {
                which,
                pcm: &side[..slot.ears.len() * n * 2],
            };
            let feed = Feed {
                midi,
                sides,
                ..Default::default()
            };
            slot.host
                .process_fed(&mut buf[part.clone()], &[], &[], feed)?;
            if let Some(over) = over {
                let at = slot.ears.iter().position(|e| usize::from(e.0) == over.side());
                let key = at.and_then(|at| side.chunks_exact(n * 2).nth(at));
                over.run(self.rack.rate, &mut buf[part], |i| {
                    key.map_or([0.; 2], |k| [k[i * 2], k[i * 2 + 1]])
                });
            }
            from += n;
        }
        slot.pad.run(buf);
        Ok(())
    }
}

impl Rack {
    pub(super) fn bind_hosted(&mut self, line: Curve) {
        let Param::Hosted { module, .. } = line.param else {
            return;
        };
        if let Some(desk) = &mut self.hosted {
            if let Some(s) = desk.slots.iter_mut().find(|s| s.id == module) {
                s.host.bind_line(line);
            }
        }
    }
    /// The plug-ins that run in this rack.
    pub(in crate::audio) fn hosts(&mut self) -> impl Iterator<Item = &mut Host> {
        let desk = self.hosted.iter_mut();
        desk.flat_map(|d| d.slots.iter_mut().map(|s| &mut s.host))
    }
    /// Whether every plug-in in it is the one that runs in the other rack, and not
    /// one that was started in its place.
    pub(super) fn same_hosts(&self, old: &Self) -> bool {
        let [new, old] = [self, old].map(|r| r.hosted.as_ref().map_or(&[][..], |d| &d.slots));
        let runs = |s: &Slot| old.iter().any(|o| o.id == s.id && s.host.same(&o.host));
        new.len() == old.len() && new.iter().all(runs)
    }
    /// Whether it hears the same as the other one, just as late.
    pub(in crate::audio) fn stands(&self, old: &Self) -> bool {
        self.delay() == old.delay() && self.key.is_some() == old.key.is_some() && self.ears().eq(old.ears())
    }
    /// The notes go on without a jump, from the other one into this one.
    pub(in crate::audio) fn straight(&mut self, old: &mut Self) {
        self.notes.straight();
        old.notes.straight();
    }
    /// Know of every key that is down, whatever became of the log. `down` tells
    /// them for a track that had no devices.
    pub(in crate::audio) fn recall(&mut self, old: &Self, down: &mut super::link::Down) {
        let log = old.made.is_some().then_some(&old.notes);
        self.notes.recall(log, down);
    }
    /// Whether its devices still know of the notes that are held, without being
    /// told again. Where they begin anew, or the log does not go on, they do not.
    pub(in crate::audio) fn recalls(&self, old: &Self) -> bool {
        let plain = |r: &Self| r.hosted.is_none() && r.delay() == 0;
        self.notes.full.is_none()
            || self.as_it_was(old) && self.stands(old)
            || old.notes.full.is_some() && plain(self) && plain(old)
    }
    /// Go on with everything that is under way in another rack of the same
    /// devices, where nothing is heard again beforehand. False if it is another
    /// one.
    pub(in crate::audio) fn go_on(&mut self, old: &mut Self) -> bool {
        let same = self.made.is_some() && self.made == old.made && self.delay() == old.delay();
        let done = same && self.ears().eq(old.ears()) && self.resume(old);
        if done {
            self.notes.go_on();
        }
        done
    }
    /// Go on with what waits for its key in the rack that this one takes the
    /// place of. A rack that is not held back by a key is ahead and hears the
    /// last moments again. False if what waits is of no use here, so that there
    /// is nothing until as much has come in anew.
    pub(in crate::audio) fn take_over(&mut self, old: &mut Self) -> bool {
        if self.ahead() > 0 {
            self.resume_ahead(old);
            return true;
        }
        if self.delay() == 0 {
            if self.as_it_was(old) && self.rate == old.rate && self.resume(old) {
                self.notes.go_on();
            } else {
                self.keep_devices(old, true);
            }
            return true;
        }
        let near = self.hears_like(old);
        let same = near && self.held.frames() == old.held.frames();
        // One like it goes on as it is, with all that is under way in it.
        if same && self.made.is_some() && self.made == old.made && self.resume(old) {
            self.notes.go_on();
            return true;
        }
        // One that waits otherwise now gets its sound at another moment, and that
        // leads over softly. What rings in the devices goes on all the same.
        if near {
            self.follow_pads(old);
            self.held.adopt(&mut old.held, 0);
            std::mem::swap(&mut self.key, &mut old.key);
            self.adopt_ears(old);
            self.keep_devices(old, true);
        }
        near
    }
    /// It listens to the same with devices that are as late, however long it waits
    /// for that.
    fn hears_like(&self, old: &Self) -> bool {
        self.latency == old.latency
            && self.key.is_some() == old.key.is_some()
            && self.ears().eq(old.ears())
    }
    /// In the next block, what comes in ends softly if `new` waits otherwise for
    /// what it listens to. True if it does.
    pub(in crate::audio) fn finish_held(&mut self, new: &Self) -> bool {
        let waits = self.held.frames() > 0 && new.held.frames() > 0;
        let moves = waits && new.held.leaps(&self.held, 0) && new.hears_like(self);
        if moves {
            self.held.finish();
        }
        moves
    }
    /// Go on with what still waits behind the plug-ins of another rack.
    pub(in crate::audio) fn follow_pads(&mut self, old: &mut Self) {
        self.pads(old, &mut |new, old| new.adopt(old, 0));
    }
    /// End softly wherever that is another time in `new`. True if it is.
    pub(in crate::audio) fn finish_pads(&mut self, new: &mut Self) -> bool {
        let mut any = false;
        new.pads(self, &mut |new, old| {
            if new.leaps(old, 0) {
                old.finish();
                any = true;
            }
        });
        any
    }
    fn pads(&mut self, old: &mut Self, f: &mut dyn FnMut(&mut Wait, &mut Wait)) {
        let (Some(new), Some(old)) = (&mut self.hosted, &mut old.hosted) else {
            return;
        };
        for s in &mut new.slots {
            if let Some(o) = old.slots.iter_mut().find(|o| o.id == s.id) {
                f(&mut s.pad, &mut o.pad);
            }
        }
    }
    /// Why the last block could not be processed. Only a mix that nobody listens
    /// to asks for it.
    pub(in crate::audio) fn trouble(&mut self) -> Result<()> {
        match self.failed.take() {
            Some(e) => Err(*e),
            None => Ok(()),
        }
    }

    /// `process` for a rack with plug-ins in it.
    pub(super) fn process_hosted(&mut self, buf: &mut [f32], start: u64) {
        let Some(mut desk) = self.hosted.take() else {
            return;
        };
        let usable = buf.len() & !1;
        let mut at = start;
        for part in buf[..usable].chunks_mut(MOST * 2) {
            self.stretch(&mut desk, part, at);
            at += part.len() as u64 / 2;
        }
        self.hosted = Some(desk);
    }
    fn stretch(&mut self, desk: &mut Desk, buf: &mut [f32], start: u64) {
        let mut jumped = self.next != Some(start);
        let first = self.next.is_none();
        self.past.open(start, jumped);
        self.held.run(buf);
        let mut modules = std::mem::take(&mut self.modules);
        // Whatever follows the input is worked out ahead of all devices.
        desk.moments.clear();
        let (base, total) = (self.past.pos, buf.len() / 2);
        let (mut from, mut at) = (0, start);
        while from < total {
            let phase = (at % TICK as u64) as usize;
            let frames = (TICK - phase).min(total - from);
            let fresh = phase == 0 || jumped;
            let snap = first && jumped;
            if fresh {
                for (n, line) in &mut self.macro_lines {
                    self.macros[*n] = line.at(at | (GRID - 1));
                }
                if snap {
                    self.trail.fill((0., self.macros));
                }
                let size = self.trail.len() - 1;
                self.trail[self.ticks & size] = (self.envelope, self.macros);
                self.near.iter_mut().for_each(|n| n.mark(at | (GRID - 1), snap));
            }
            desk.moments.push(Moment {
                at,
                from,
                frames,
                fresh,
                snap,
                jumped,
                pos: base + from as u64,
                ticks: self.ticks,
                envelope: self.envelope,
                macros: self.macros,
            });
            if fresh {
                self.ticks = self.ticks.wrapping_add(1);
                jumped = false;
            }
            for f in buf[from * 2..(from + frames) * 2].chunks_exact_mut(2) {
                for x in f.iter_mut() {
                    *x = if x.is_finite() {
                        x.clamp(-RAIL, RAIL)
                    } else {
                        0.
                    };
                }
                let peak = f[0].abs().max(f[1].abs());
                let rate = self.follow[usize::from(peak <= self.envelope)];
                self.envelope = flush(self.envelope + (peak - self.envelope) * rate);
            }
            let chunk = &buf[from * 2..(from + frames) * 2];
            self.near.iter_mut().for_each(|n| n.hear(chunk));
            from += frames;
            at += frames as u64;
        }
        self.ears.iter_mut().for_each(|e| e.take(buf));
        let after = (self.envelope, self.macros, self.ticks);
        let mut scene = Scene {
            key: self.key.as_ref().map_or(0, |k| k.at()),
            notes: self.notes.now(),
            rack: self,
            desk,
        };
        let done = scene.chain(&mut modules, buf, 0);
        let (key, notes) = (scene.key, scene.notes);
        (self.envelope, self.macros, self.ticks) = after;
        self.past.pos = base + total as u64;
        if let Some(ring) = &mut self.key {
            ring.stand(key.wrapping_add(total));
        }
        self.notes.stand(notes + total as u64);
        self.ears.iter_mut().for_each(|e| e.ring.advance(total));
        let behind = desk.slots.iter().map(|s| s.behind).max().unwrap_or(0);
        let old = self.past.pos.saturating_sub(behind as u64);
        desk.notes.retain(|n| n.0 >= old);
        self.modules = modules;
        self.next = Some(start + total as u64);
        if let Err(e) = done {
            self.failed.get_or_insert(Box::new(e));
        }
    }
}
