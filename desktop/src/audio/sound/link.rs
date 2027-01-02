// SPDX-License-Identifier: GPL-3.0-or-later
//! What connects a rack to the engine around it: latency, the sidechain key,
//! the notes its track is playing, edits while it runs and the taps that show
//! it on screen.
use super::{
    kit::whole,
    overheard::{Keyhole, Over},
    *,
};

/// Instead of a module, for a tap on what leaves the whole sound. Modules get
/// the lowest numbers that are free, and never so many.
pub const OUTLET: u16 = u16::MAX;

impl Module {
    #[cfg(test)]
    pub fn latency(&self) -> usize {
        self.latency_at(Rate::FILE)
    }
    /// Frames between a signal entering and leaving this module, in an engine
    /// at some rate.
    pub fn latency_at(&self, rate: Rate) -> usize {
        let hosted = self
            .hosted
            .as_ref()
            .map_or(0, |p| whole(p.latency(rate) as usize));
        catalog::latency(self.kind, &self.params, rate) + hosted + nest::slowest(self, rate)
    }
    /// Whether a parameter only takes effect when the sound is prepared.
    pub fn settled(&self, param: usize) -> bool {
        param < self.kind.specs().len() && catalog::settled(self.kind, &self.params, param)
    }
    /// Takes the sidechain key of its channel. One with a source of its own
    /// does not.
    pub fn listens(&self) -> bool {
        self.on
            && (self.asks() && self.tap.is_none()
                || self.chains.iter().flatten().any(Module::listens))
    }
}
/// Latency of modules one after another.
pub fn latency(list: &[Module], rate: Rate) -> usize {
    list.iter().filter(|m| m.on).map(|m| m.latency_at(rate)).sum()
}
impl Patch {
    #[cfg(test)]
    pub fn latency(&self) -> usize {
        self.latency_at(Rate::FILE)
    }
    /// Frames between a signal entering and leaving the whole sound, in an
    /// engine at some rate.
    pub fn latency_at(&self, rate: Rate) -> usize {
        if self.enabled {
            latency(&self.modules, rate)
        } else {
            0
        }
    }
    pub fn listens(&self) -> bool {
        self.enabled && self.modules.iter().any(Module::listens)
    }
    /// Whether any module follows the notes of its track.
    pub fn follows(&self) -> bool {
        fn any(list: &[Module]) -> bool {
            list.iter().any(|m| {
                let hosted = m.hosted.as_ref().is_some_and(|p| p.has().hears);
                m.on && (hosted
                    || catalog::follows(m.kind, &m.params)
                    || m.chains.iter().any(|c| any(c)))
            })
        }
        self.enabled && any(&self.modules)
    }
    /// The changes that lead from `old` to this patch, if a running rack can
    /// make them all without being built again.
    pub fn changes(&self, old: &Self) -> Option<Vec<(u16, usize, f32)>> {
        // The engine only brings a key or notes to where they are used.
        if self.listens() != old.listens() || self.follows() != old.follows() {
            return None;
        }
        if ear::list(self) != ear::list(old) {
            return None;
        }
        let mut out = vec![];
        let mut plain = self.clone();
        for i in 0..self.len() {
            let (new, was) = (plain.module_mut(i)?, old.module(i)?);
            if new.kind != was.kind || new.id != was.id || new.params.len() != was.params.len() {
                return None;
            }
            // Its own settings go to the plug-in without a detour.
            if new
                .hosted
                .as_deref()
                .zip(was.hosted.as_deref())
                .is_some_and(|(a, b)| a.alike(b))
            {
                new.hosted.clone_from(&was.hosted);
            }
            for n in 0..new.params.len() {
                if new.params[n] != was.params[n] {
                    if catalog::settled(new.kind, &was.params, n) {
                        return None;
                    }
                    out.push((new.id, n, new.params[n]));
                    new.params[n] = was.params[n];
                }
            }
        }
        (plain == *old).then_some(out)
    }
}

impl Rack {
    /// Frames between a signal entering and leaving, without `hold`.
    pub fn latency(&self) -> usize {
        self.latency
    }
    /// Wait this long before processing, so a key that arrives late lines up.
    pub(in crate::audio) fn hold(&mut self, frames: usize) {
        self.held = Wait::new(frames);
        self.retime();
    }
    /// The signal arrives this late, so modulation has to run as late.
    pub(in crate::audio) fn behind(&mut self, frames: usize) {
        self.late = frames;
        self.retime();
    }
    /// Tell everything that follows the song how late its signal is.
    pub(super) fn retime(&mut self) {
        let late = self.late + self.held.frames();
        self.notes.late = late;
        self.macro_lines.iter_mut().for_each(|l| l.1.behind(late));
        self.near.iter_mut().for_each(|n| n.line.behind(late));
        for p in &mut self.modules {
            p.each(&mut |p| {
                let lag = late + p.lag;
                p.lines.iter_mut().for_each(|l| l.1.behind(lag));
            });
        }
        if let Some(desk) = &mut self.hosted {
            desk.retime(late);
        }
    }
    /// Whatever feeds this sound listens to another track as well, and cannot
    /// run ahead of it.
    pub(in crate::audio) fn tie(&mut self, tied: bool) {
        self.tied = tied;
    }
    /// How much further ahead the engine must read for this sound to be on
    /// time. One that waits for a key cannot be, and others wait for it.
    pub(in crate::audio) fn ahead(&self) -> usize {
        if self.held.frames() > 0 || self.tied {
            0
        } else {
            self.latency
        }
    }
    /// Whether it may be read ahead for.
    pub(in crate::audio) fn free(&self) -> bool {
        self.held.frames() == 0 && !self.tied
    }
    /// Frames between the signal coming in and going out, with every wait.
    pub(in crate::audio) fn delay(&self) -> usize {
        self.held.frames() + self.latency
    }
    /// Whether any module uses the sidechain key.
    pub(in crate::audio) fn listens(&self) -> bool {
        self.key.is_some()
    }
    /// The key for the frames processed next.
    pub(in crate::audio) fn hear(&mut self, key: &[f32]) {
        if let Some(ring) = &mut self.key {
            ring.write(key);
        }
    }
    /// The last frames were only a run-up. The key for them is still to come.
    pub(in crate::audio) fn rewind(&mut self, frames: usize) {
        if let Some(ring) = &mut self.key {
            ring.at = ring.at.wrapping_sub(frames);
        }
        self.rewind_ears(frames);
    }
    /// Notes starting and ending in the frames processed next, by offset.
    pub(in crate::audio) fn play(&mut self, events: &[(u16, u8, u8)]) {
        // What is skipped has been heard with all its notes.
        if self.active && self.skip == 0 {
            self.notes.play(events);
            if let Some(desk) = &mut self.hosted {
                desk.play(self.past.pos, events);
            }
        }
    }
    /// Move a parameter while running. It glides there without clicks.
    pub(in crate::audio) fn set(&mut self, module: u16, param: usize, value: f32) {
        if let Some(made) = &mut self.made {
            let m = made.index_of(module).and_then(|i| made.module_mut(i));
            if let Some(v) = m.and_then(|m| m.params.get_mut(param)) {
                *v = value;
            }
        }
        for p in &mut self.modules {
            p.each(&mut |p| {
                let specs = p.kind.specs();
                let known = p.id == module && param < specs.len();
                if known && !catalog::settled(p.kind, &p.rest, param) {
                    if let Some((_, line)) = p.lines.iter_mut().find(|l| l.0 == param) {
                        // Its curve comes first, if it has any points.
                        line.move_rest(specs[param].norm(value));
                        return;
                    }
                    p.rest[param] = value;
                    p.landed[param] = false;
                    p.base[param] = specs[param].norm(value);
                    p.moving = true;
                }
            });
        }
    }
    /// Let a follower listen to what comes into a module.
    pub(in crate::audio) fn overhear(&mut self, module: u16, ear: &Arc<Ear>) {
        if let Some(p) = self.modules.iter_mut().find_map(|p| p.find(module)) {
            p.ear = Some(ear.clone());
        }
    }
    /// Show these modules, and no others. `OUTLET` is what leaves the last one.
    pub(in crate::audio) fn watch<'a>(
        &mut self,
        taps: impl Iterator<Item = (u16, &'a Arc<Tap>)> + Clone,
    ) {
        self.outlet = taps.clone().find(|t| t.0 == OUTLET).map(|t| t.1.clone());
        for p in &mut self.modules {
            p.each(&mut |p| {
                let found = taps.clone().find(|t| t.0 == p.id);
                p.tap = found.map(|t| t.1.clone());
            });
        }
    }
    /// Look at the keys of these modules, and at no others.
    pub(in crate::audio) fn look<'a>(
        &mut self,
        all: impl Iterator<Item = (u16, &'a Arc<Keyhole>)> + Clone,
    ) {
        for p in &mut self.modules {
            p.each(&mut |p| {
                let found = all.clone().find(|t| t.0 == p.id);
                Over::look(&mut p.over, found.map(|t| t.1));
            });
        }
    }
}

/// The sidechain key, one block at a time, with enough history for modules
/// that hear the signal late.
pub(super) struct KeyRing {
    data: Box<[[f32; 2]]>,
    head: usize,
    at: usize,
}
impl KeyRing {
    pub fn new(latency: usize) -> Self {
        Self {
            data: vec![[0.; 2]; (latency + 2048).next_power_of_two()].into(),
            head: 0,
            at: 0,
        }
    }
    pub fn write(&mut self, key: &[f32]) {
        self.at = self.head;
        let mask = self.data.len() - 1;
        for f in key.chunks_exact(2) {
            let clean = |x: f32| if x.is_finite() { x } else { 0. };
            self.data[self.head & mask] = [clean(f[0]), clean(f[1])];
            self.head = self.head.wrapping_add(1);
        }
    }
    /// As `write`, frame by frame.
    pub fn fill(&mut self, fill: impl FnOnce(&mut dyn FnMut([f32; 2]))) {
        self.at = self.head;
        let (data, head) = (&mut self.data, &mut self.head);
        let mask = data.len() - 1;
        fill(&mut |x| {
            let clean = |x: f32| if x.is_finite() { x } else { 0. };
            data[*head & mask] = x.map(clean);
            *head = head.wrapping_add(1);
        });
    }
    pub fn advance(&mut self, frames: usize) {
        self.at = self.at.wrapping_add(frames);
    }
    pub fn back(&mut self, frames: usize) {
        self.at = self.at.wrapping_sub(frames);
    }
    pub fn at(&self) -> usize {
        self.at
    }
    pub fn stand(&mut self, at: usize) {
        self.at = at;
    }
    /// The frames from the `from`th that comes next on, for a device with this
    /// lag.
    pub fn read(&self, from: usize, lag: usize, out: &mut [f32]) {
        let mask = self.data.len() - 1;
        let first = self.at.wrapping_add(from).wrapping_sub(lag);
        for (i, f) in out.chunks_exact_mut(2).enumerate() {
            f.copy_from_slice(&self.data[first.wrapping_add(i) & mask]);
        }
    }
}

/// The keys held at some moment, latest first.
#[derive(Clone, Copy, Default)]
pub(super) struct Keys {
    pub held: [u8; 8],
    pub count: usize,
    /// The latest key, also after it was let go. Zero before the first.
    pub last: u8,
    /// This began with a key that went down, and not with one that came up.
    struck: bool,
}
/// Tells all keys that are down, one after the other.
pub type Down<'a> = dyn FnMut(&mut dyn FnMut(u8)) + 'a;
const LOG: usize = 256;
pub(super) struct NoteLog {
    log: Box<[(u64, Keys)]>,
    count: usize,
    now: u64,
    late: usize,
    /// Its rack goes on in another version of the project.
    pub again: bool,
    /// And so do the notes, without a jump: nobody tells them again.
    straight: bool,
    /// All there is to know, for a sound with a device that asks for it.
    pub full: Option<Box<volts::score::Score>>,
}
impl NoteLog {
    pub fn new(full: Option<Box<volts::score::Score>>) -> Self {
        Self {
            log: vec![(0, Keys::default()); LOG].into(),
            count: 0,
            now: 0,
            late: 0,
            again: false,
            straight: false,
            full,
        }
    }
    pub fn play(&mut self, events: &[(u16, u8, u8)]) {
        let mut keys = self.log[self.count % LOG].1;
        for &(at, key, velocity) in events {
            if let Some(i) = keys.held[..keys.count].iter().position(|k| *k == key) {
                keys.held.copy_within(i + 1..keys.count, i);
                keys.count -= 1;
            }
            keys.struck = velocity > 0;
            if velocity > 0 {
                keys.count = (keys.count + 1).min(keys.held.len());
                let kept = keys.count - 1;
                keys.held.copy_within(..kept, 1);
                (keys.held[0], keys.last) = (key, key);
            }
            self.count += 1;
            self.log[self.count % LOG] = (self.now + at as u64, keys);
        }
    }
    /// Whoever tells the notes from now on tells those again that are held.
    pub fn go_on(&mut self) {
        if std::mem::take(&mut self.straight) {
            return;
        }
        let mut keys = self.log[self.count % LOG].1;
        keys.count = 0;
        self.count += 1;
        self.log[self.count % LOG] = (self.now, keys);
        self.again = true;
    }
    pub fn straight(&mut self) {
        self.straight = true;
    }
    /// The keys that are down, where the log of the rack before did not come
    /// along with them. Without one, `down` tells them.
    pub fn recall(&mut self, old: Option<&Self>, down: &mut Down) {
        if !std::mem::take(&mut self.straight) {
            return;
        }
        match old {
            Some(old) => {
                self.count += 1;
                self.log[self.count % LOG] = (self.now, old.log[old.count % LOG].1);
            }
            None => down(&mut |k| self.play(&[(0, k, 1)])),
        }
    }
    pub fn advance(&mut self, frames: usize) {
        self.now += frames as u64;
    }
    pub fn now(&self) -> u64 {
        self.now
    }
    pub fn stand(&mut self, now: u64) {
        self.now = now;
    }
    /// The keys after the event behind the first `seen`, once it is heard at a
    /// place with this lag, and whether a key went down.
    pub fn next(&self, seen: &mut usize, lag: usize) -> Option<(Keys, bool)> {
        *seen = (*seen).max(self.count.saturating_sub(LOG - 1));
        let then = self.now.saturating_sub((lag + self.late) as u64);
        let (when, keys) = self.log[(*seen + 1) % LOG];
        if *seen >= self.count || when > then {
            return None;
        }
        *seen += 1;
        Some((keys, keys.struck))
    }
    fn at(&self, lag: usize) -> Keys {
        let then = self.now.saturating_sub((lag + self.late) as u64);
        let known = self.count.min(LOG - 1);
        (0..=known)
            .map(|back| self.log[(self.count - back) % LOG])
            .find(|entry| entry.0 <= then)
            .map_or(Keys::default(), |entry| entry.1)
    }
}

/// Everything besides the signal that a device can listen to.
#[derive(Clone, Copy)]
pub(super) struct Cue<'a> {
    key: Option<&'a KeyRing>,
    /// What devices listen to on their own, the one that is meant, and how many
    /// frames their rings are behind.
    pub(super) ears: &'a [ear::Ring],
    pub(super) own: Option<&'a KeyRing>,
    /// The key behind the devices that it goes through, for this call.
    given: Option<&'a [f32]>,
    skip: usize,
    notes: &'a NoteLog,
    lag: usize,
    /// Frames of the call that were taken before.
    from: usize,
    /// The song as it came in, and how late the signal was by then.
    past: Option<(&'a Past, usize)>,
}
/// Where in the song a frame is, with the tempo there in full.
#[derive(Clone, Copy)]
pub(super) struct Song<'a> {
    pub frame: i64,
    pub section: &'a Section,
    /// Frames for which it goes on from there without a jump.
    pub room: u64,
    /// It came in, and is not from before the rack began.
    pub begun: bool,
}
impl<'a> Cue<'a> {
    pub fn new(key: Option<&'a KeyRing>, notes: &'a NoteLog) -> Self {
        Self {
            key,
            ears: &[],
            own: None,
            given: None,
            skip: 0,
            notes,
            lag: 0,
            from: 0,
            past: None,
        }
    }
    pub fn along(self, past: &'a Past, late: usize) -> Self {
        Self {
            past: Some((past, late)),
            ..self
        }
    }
    /// With the rings that devices of their own listen to, `skip` frames on.
    pub fn with(self, ears: &'a [ear::Ring], skip: usize) -> Self {
        Self { ears, skip, ..self }
    }
    /// The place in the song of frame `i` of this call.
    pub fn song(&self, i: usize) -> Song<'a> {
        const NONE: Section = Section::START;
        match self.past {
            Some((past, late)) => {
                let pos = past.pos + (self.from + i) as u64;
                past.song(pos, late + self.lag)
            }
            None => Song {
                frame: 0,
                section: &NONE,
                room: u64::MAX,
                begun: false,
            },
        }
    }
    /// The performance frame of frame `i` of this call.
    pub fn due(&self, i: usize) -> i64 {
        self.past.map_or(0, |(past, late)| {
            let pos = past.pos as i64 + (self.from + i) as i64;
            pos + past.shift - (late + self.lag) as i64
        })
    }
    /// The scene that was launched last, and the performance frame of that.
    pub fn scene(&self) -> Option<(i64, u16)> {
        self.past.and_then(|p| p.0.scene)
    }
    pub fn behind(self, lag: usize) -> Self {
        Self { lag, ..self }
    }
    /// What is left behind the first frames.
    pub fn after(self, frames: usize) -> Self {
        Self {
            from: self.from + frames,
            ..self
        }
    }
    /// The key for a device with a source of its own, or that of the channel.
    pub(super) fn tuned(self, own: Option<usize>) -> Self {
        Self {
            own: own.and_then(|n| self.ears.get(n)).map(|e| &e.ring),
            ..self
        }
    }
    pub(super) fn given(self, key: &'a [f32]) -> Self {
        Self {
            given: Some(key),
            ..self
        }
    }
    /// What a device goes by in place of its own signal and of any key, as that
    /// went through other devices first.
    #[inline]
    pub(super) fn through(&self, i: usize) -> Option<[f32; 2]> {
        self.given.map(|k| [k[i * 2], k[i * 2 + 1]])
    }
    /// The sidechain key at frame `i` of this call. Silence without one.
    pub fn key(&self, i: usize) -> [f32; 2] {
        let (ring, from) = match self.own {
            Some(own) => (Some(own), self.from + self.skip),
            None => (self.key, self.from),
        };
        ring.map_or([0.; 2], |k| {
            k.data[k.at.wrapping_add(from + i).wrapping_sub(self.lag) & (k.data.len() - 1)]
        })
    }
    pub fn notes(&self) -> &'a NoteLog {
        self.notes
    }
    pub fn keys(&self) -> Keys {
        self.notes.at(self.lag)
    }
    /// The frame of the notes that belongs to the first one of this call.
    pub fn moment(&self) -> i64 {
        self.notes.now as i64 + self.from as i64 - (self.lag + self.notes.late) as i64
    }
    /// The next thing in the notes before frame `end` that was not seen yet.
    pub fn heard(&self, seen: &mut u64, end: i64) -> Option<(i64, volts::score::Say)> {
        self.notes.full.as_ref()?.next(seen, end)
    }
}
