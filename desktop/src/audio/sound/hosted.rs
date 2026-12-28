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
    kit::whole,
    link::{Cue, KeyRing},
    *,
};
use crate::audio::plugins::{Feed, Host, Midi, Plugin, Tap as Ear};
use crate::session::Section;
use anyhow::Context;

/// Longest stretch processed at once.
const MOST: usize = crate::audio::BLOCK;
/// Notes on their way to plug-ins that are behind a latency.
const NOTES: usize = 4096;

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
        match &self.hosted {
            Some(p) => p.name(),
            None => self.kind.name().into(),
        }
    }
    /// Whether it or a device inside of it is a plug-in.
    fn hosts(&self) -> bool {
        self.hosted.is_some() || self.chains.iter().flatten().any(Self::hosts)
    }
}
pub(super) fn valid(m: &Module) -> bool {
    m.hosted.is_some() == (m.kind == Kind::Plugin) && m.hosted.as_ref().is_none_or(|p| p.valid())
}

/// One plug-in of the rack.
struct Slot {
    id: u16,
    host: Host,
    /// Fills its latency up to a whole tick.
    pad: Wait,
    /// Latency of what comes before it, and of all that and of the waits
    /// around the rack.
    lag: usize,
    behind: usize,
    /// Which of the rings it listens to.
    ear: Option<usize>,
    hears: bool,
    /// The timeline frame and the tempo section it expects next.
    next: Option<(u64, u64)>,
}
/// One tick, or the part of it that lies in this block.
#[derive(Clone, Copy)]
struct Moment {
    /// Timeline frame, and position in the block.
    at: u64,
    from: usize,
    frames: usize,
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
    slots: Vec<Slot>,
    ears: Vec<(Ear, KeyRing)>,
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
    pub fn open(patch: &Patch) -> Result<(Option<Box<Self>>, Option<Patch>)> {
        if !patch.enabled || !patch.modules.iter().any(Module::hosts) {
            return Ok((None, None));
        }
        let mut patch = patch.clone();
        let mut slots = vec![];
        let mut ears: Vec<(Ear, KeyRing)> = vec![];
        open(&mut patch.modules, &mut |id, plugin| {
            let host = Host::for_mix(plugin, 0)?;
            anyhow::ensure!(
                host.latency() <= RATE as u32 * 2,
                "Plugin latency exceeds two seconds"
            );
            let has = host.has().clone();
            let late = has.latency as usize;
            plugin.note(has);
            let ear = plugin.key.filter(|_| plugin.has().side).map(|key| {
                let known = ears.iter().position(|e| e.0 == key);
                known.unwrap_or_else(|| {
                    ears.push((key, KeyRing::new(0)));
                    ears.len() - 1
                })
            });
            slots.push(Slot {
                id,
                hears: plugin.has().hears,
                host,
                pad: Wait::new(whole(late) - late),
                lag: 0,
                behind: 0,
                ear,
                next: None,
            });
            Ok(())
        })?;
        let latency = patch.latency();
        for (_, ring) in &mut ears {
            *ring = KeyRing::new(latency);
        }
        lags(&patch.modules, 0, &mut |id, lag| {
            for s in slots.iter_mut().filter(|s| s.id == id) {
                (s.lag, s.behind) = (lag, lag);
            }
        });
        let desk = Self {
            slots,
            ears,
            moments: Vec::with_capacity(MOST / TICK + 2),
            sections: Vec::with_capacity(16),
            notes: Vec::with_capacity(NOTES),
            midi: Vec::with_capacity(NOTES),
            side: vec![0.; MOST * 2].into(),
            room: (0..MAX_DEPTH * (MAX_CHAINS + 1))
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
fn open(list: &mut [Module], f: &mut dyn FnMut(u16, &mut Plugin) -> Result<()>) -> Result<()> {
    for m in list.iter_mut().filter(|m| m.on) {
        if let Some(p) = &mut m.hosted {
            f(m.id, p)?;
        }
        for c in &mut m.chains {
            open(c, f)?;
        }
    }
    Ok(())
}
/// The latency ahead of every module, as `Proc::chain` has it.
fn lags(list: &[Module], mut lag: usize, f: &mut dyn FnMut(u16, usize)) {
    for m in list.iter().filter(|m| m.on) {
        f(m.id, lag);
        let own = catalog::latency(m.kind, &m.params);
        for c in &m.chains {
            lags(c, lag + own, f);
        }
        lag += m.latency();
    }
}

impl Proc {
    fn hosts(&self) -> bool {
        match &self.dsp {
            Dsp::Plugin => true,
            Dsp::Split(_, _, chains) => chains.iter().flatten().any(Self::hosts),
            _ => false,
        }
    }
    /// What `run` does behind the device itself, for the frames of one tick.
    fn blend(&mut self, buf: &mut [f32], dry: &mut [f32], at: usize) {
        self.wait.run(dry);
        let (from, to) = (self.from[0], self.to[0]);
        if self.kind.mixes() && (from < 1. || to < 1.) {
            let frames = buf.chunks_exact_mut(2).zip(dry.chunks_exact(2));
            for (i, (f, d)) in frames.enumerate() {
                let mix = from + (to - from) * ((at + i + 1) as f32 / TICK as f32);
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
        }
    }
}

/// The state of a rack that its devices look at, moved to one of the moments.
struct Scene<'a> {
    rack: &'a mut Rack,
    desk: &'a mut Desk,
    /// Where the rings of the rack stood as the block began.
    key: usize,
    notes: u64,
}
impl Scene<'_> {
    fn tick(&mut self, p: &mut Proc, m: &Moment) {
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
    fn phase(m: &Moment) -> usize {
        (m.at % TICK as u64) as usize
    }
    fn cue(&mut self, m: &Moment) -> Cue<'_> {
        if let Some(key) = &mut self.rack.key {
            key.stand(self.key.wrapping_add(m.from));
        }
        self.rack.notes.stand(self.notes + m.from as u64);
        Cue::new(self.rack.key.as_deref(), &self.rack.notes)
    }
    /// One device after another over the whole block.
    fn chain(&mut self, list: &mut [Proc], buf: &mut [f32], depth: usize) -> Result<()> {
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
            let mut dry = [0f32; MOST * 2];
            let dry = &mut dry[..buf.len()];
            dry.copy_from_slice(buf);
            if matches!(p.dsp, Dsp::Plugin) {
                self.host(p.id, buf)?;
                for i in 0..self.desk.moments.len() {
                    let m = self.desk.moments[i];
                    self.tick(p, &m);
                    let part = m.from * 2..(m.from + m.frames) * 2;
                    p.blend(&mut buf[part.clone()], &mut dry[part], Self::phase(&m));
                }
                continue;
            }
            self.split(p, buf, dry, depth)?;
        }
        Ok(())
    }
    /// As the split of `Proc::run`, with whole blocks for its chains.
    fn split(
        &mut self,
        p: &mut Proc,
        buf: &mut [f32],
        dry: &mut [f32],
        depth: usize,
    ) -> Result<()> {
        let first = depth * (MAX_CHAINS + 1);
        let count = match &p.dsp {
            Dsp::Split(_, _, chains) => chains.len(),
            _ => return Ok(()),
        };
        let mut feeds: [Box<[f32]>; MAX_CHAINS] =
            std::array::from_fn(|n| std::mem::take(&mut self.desk.room[first + n]));
        let mut ramps = [([0f32; 2], 0usize); MOST / TICK + 2];
        for i in 0..self.desk.moments.len() {
            let m = self.desk.moments[i];
            // The devices inside get their ticks when it is their turn.
            let mut inner = vec![];
            if let Dsp::Split(_, _, chains) = &mut p.dsp {
                std::mem::swap(&mut inner, chains);
            }
            self.tick(p, &m);
            if let Dsp::Split(_, _, chains) = &mut p.dsp {
                std::mem::swap(&mut inner, chains);
            }
            ramps[i] = ([p.from[0], p.to[0]], Self::phase(&m));
            let part = m.from * 2..(m.from + m.frames) * 2;
            let x = &dry[part.clone()];
            let Dsp::Split(divider, routing, _) = &mut p.dsp else {
                continue;
            };
            let mut parts = [[0.; TICK * 2]; spectral::PARTS];
            if let Some(s) = &mut divider.spectral {
                s.run(&p.to, &buf[part.clone()], &mut parts);
                for (feed, y) in feeds.iter_mut().zip(&parts).take(count) {
                    feed[part.clone()].copy_from_slice(&y[..x.len()]);
                }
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
        if let Dsp::Split(divider, _, chains) = &mut p.dsp {
            for (n, chain) in chains.iter_mut().enumerate() {
                let feed = &mut feeds[n][..buf.len()];
                done = done.and_then(|_| self.chain(chain, feed, depth + 1));
                divider.waits[n].run(feed);
                for (y, x) in buf.iter_mut().zip(&*feed) {
                    *y += *x;
                }
            }
        }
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
    /// The block of one plug-in, in as many parts as its place in the song has.
    fn host(&mut self, id: u16, buf: &mut [f32]) -> Result<()> {
        let Desk {
            slots,
            ears,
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
            let heard = match slot.ear {
                Some(i) => {
                    let side = &mut side[..n * 2];
                    // The key is in step with what comes into the rack.
                    ears[i].1.read(from, slot.lag, side);
                    &*side
                }
                None => &[],
            };
            let feed = Feed {
                midi,
                side: heard,
                ..Feed::default()
            };
            slot.host
                .process_fed(&mut buf[part.clone()], &[], &[], feed)?;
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
    /// What its plug-ins listen to.
    pub(in crate::audio) fn ears(&self) -> impl Iterator<Item = Ear> + '_ {
        let desk = self.hosted.iter();
        desk.flat_map(|d| d.ears.iter().map(|e| e.0))
    }
    /// What the ear with this number hears in the frames that come next.
    pub(in crate::audio) fn listen(&mut self, ear: usize, key: &[f32]) {
        if let Some((_, ring)) = self.hosted.as_mut().and_then(|d| d.ears.get_mut(ear)) {
            ring.write(key);
        }
    }
    /// Go on with what waits for its key in the rack that this one takes the
    /// place of. A rack that is not held back by a key is ahead and hears the
    /// last moments again. False if what waits is of no use here, so that there
    /// is nothing until as much has come in anew.
    pub(in crate::audio) fn take_over(&mut self, old: &mut Self) -> bool {
        if self.ahead() > 0 || self.delay() == 0 {
            return true;
        }
        let same = (self.held.frames(), self.latency) == (old.held.frames(), old.latency)
            && self.key.is_some() == old.key.is_some()
            && self.ears().eq(old.ears());
        if same {
            self.held.adopt(&mut old.held, 0);
            std::mem::swap(&mut self.key, &mut old.key);
            if let (Some(new), Some(old)) = (&mut self.hosted, &mut old.hosted) {
                std::mem::swap(&mut new.ears, &mut old.ears);
            }
        }
        same
    }
    pub(super) fn rewind_ears(&mut self, frames: usize) {
        for (_, ring) in self.hosted.iter_mut().flat_map(|d| &mut d.ears) {
            ring.back(frames);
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
            from += frames;
            at += frames as u64;
        }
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
        for (_, ring) in &mut desk.ears {
            ring.advance(total);
        }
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
