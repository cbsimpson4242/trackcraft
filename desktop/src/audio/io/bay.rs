// SPDX-License-Identifier: GPL-3.0-or-later
//! Hardware in the middle of a chain of devices.
//!
//! A hardware effect sends its input out of the computer and goes on with what
//! comes back. The mix is made well ahead of the speakers, so a return can only
//! be there in time if the device is late by more than the mix is ahead. It
//! states that much latency, and everything else waits for it, as for any other
//! device with a latency. What it hears is therefore always the return of just
//! what it has sent, to the frame, whatever the buffers are.
//!
//! The thread that makes the mix owns a `Crane`. Ahead of every block it puts
//! the returns of the block where the devices find them, and behind it it takes
//! away what they send. Devices only read and write numbers in a ring.
//!
//! Outside of real time there is no hardware. A pass in real time can keep every
//! return in a file, and with those any export can run as fast as it likes and
//! gives what was heard, bit for bit.
//!
//! What is played live does not run ahead of the speakers (`audio/live.rs`), so
//! there a return only has to be in time for the callback after the one in
//! which it came. Each of the two parts has a bay of its own, and `near` of it
//! says how much less the devices there are late. Everything else is the same:
//! the number of a frame is that of the moment at which it goes out.
use crate::lang::say;
use super::{
    ports::Jack,
    rig::{Holes, Plug, Rig},
    wiring::Feed,
    *,
};
use automation::Owner;
use session::{control::Output, rig::Way};
use sound::{Kind, Module};
use std::{
    cell::RefCell,
    io::{Read, Write},
};

/// Frames that a device is late on top of its own delay: the queue to the
/// speakers, a few blocks of the largest buffer, and the filters of a device
/// that runs at another rate.
pub const HEAD: usize = 8192;
/// Like the numbers below it is meant for 44.1 and 48 kHz, and a timeline with
/// more frames in a second has as many times more of them.
pub fn head(rate: Rate) -> usize {
    HEAD * rate.fold()
}
/// The same for hardware in the callback of a device that asks for `block`
/// frames of the timeline at a time: what goes out in one callback may come
/// back after the next one has begun, and there are the filters.
pub fn near(block: usize) -> usize {
    (block.max(64) * 2 + 64).next_multiple_of(16)
}
thread_local! {
    /// What takes the place of `head` for devices that are built on this thread.
    static NEAR: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
/// While this lives, devices are built for a bay with so much `near`.
pub(in crate::audio) struct Nearby(Option<usize>);
impl Nearby {
    fn enter(near: Option<usize>) -> Self {
        Self(NEAR.replace(near))
    }
}
impl Drop for Nearby {
    fn drop(&mut self) {
        NEAR.set(self.0);
    }
}
/// Frames that a mix with hardware is further behind than it has to be if it has
/// plug-ins, so that these can take so much longer while it plays.
pub const SPARE: usize = 4096;
/// Longest delay that can be made up for, as a project counts it: in frames at
/// the rate of files.
pub const LATEST: usize = Rate::FILE.usize();
/// Frames of the timeline that the queue to the speakers may hold.
pub const QUEUE: usize = 4096;
/// Most frames of one callback that this leaves room for.
pub const BLOCKS: usize = 1536;
/// With less than that left, the mix goes on without a return that is late.
pub const LOW: usize = 1024;
const RING: usize = (HEAD + LATEST + 4 * BLOCK).next_power_of_two();

/// What has a connector of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seat {
    /// A device in a chain.
    #[default]
    Device,
    /// A modulator that reads a voltage.
    Modulator,
    /// A module of a patch.
    Node,
    /// Whatever in a chain has an input as its key: devices, modulators and
    /// modules of a patch. Its number is that of the input.
    Key,
}
/// A hardware device somewhere in a project.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub owner: Owner,
    /// The way to its chain, in the instrument containers of a track.
    pub way: Way,
    /// What it is, and its lasting address there.
    pub seat: Seat,
    pub module: u16,
    /// Where it sends its input, if it does.
    pub to: Option<Jack>,
    pub from: Option<Jack>,
    /// Frames from a send to its return, at the rate of files.
    pub late: usize,
    /// Frames of the timeline that it is late with what comes back.
    lead: usize,
    /// Where the notes of its track go.
    pub notes: Option<Output>,
}
pub fn hardware(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::HardwareFx | Kind::HardwareSynth | Kind::VoltSynth
    )
}
/// Position of a setting that both kinds have.
fn setting(m: &Module, name: &str) -> f32 {
    let at = m.kind.specs().iter().position(|s| s.name == name);
    at.and_then(|i| m.params.get(i)).copied().unwrap_or(0.)
}
impl Spot {
    pub fn of(owner: Owner, way: Way, m: &Module, rate: Rate) -> Self {
        let notes = (m.kind == Kind::HardwareSynth).then(|| Output {
            port: m.port.clone().unwrap_or_default(),
            channel: (setting(m, "Channel").round() as u8).clamp(1, 16) - 1,
            ..Output::default()
        });
        let late = setting(m, "Delay").round().max(0.) as usize;
        Self {
            owner,
            way,
            seat: Seat::Device,
            module: m.id,
            to: Jack::of_code(setting(m, "Send to")),
            from: Jack::of_code(setting(m, "Return")),
            late,
            lead: latency(late, rate),
            notes,
        }
    }
}
/// Those among some modulators that read a voltage.
fn gauges(all: &mut Vec<Spot>, at: (Owner, Way), list: &modulation::Modulators, rate: Rate) {
    let (owner, way) = at;
    let mine = list.list.iter().filter(|m| m.on);
    for m in mine.filter(|m| m.kind == modulation::Kind::VoltIn) {
        all.push(Spot {
            owner,
            way,
            seat: Seat::Modulator,
            module: m.id,
            to: None,
            from: Jack::of_code(m.param(modulation::volts::INPUT)),
            late: 0,
            lead: latency(0, rate),
            notes: None,
        });
    }
}
/// The inputs that somebody in a chain has as a key.
fn keys(
    all: &mut Vec<Spot>,
    (owner, way): (Owner, Way),
    patch: &sound::Patch,
    others: impl Iterator<Item = plugins::Tap>,
    rate: Rate,
) {
    let mut jacks: Vec<Jack> = sound::ear::jacks(patch).collect();
    for jack in others.filter_map(|t| t.jack()) {
        if !jacks.contains(&jack) {
            jacks.push(jack);
        }
    }
    for jack in jacks {
        all.push(Spot {
            owner,
            way,
            seat: Seat::Key,
            module: Jack::code(Some(jack)) as u16,
            to: None,
            from: Some(jack),
            late: 0,
            lead: latency(0, rate),
            notes: None,
        });
    }
}
/// Goes to every device of a patch that is on and not deactivated, wherever they
/// are nested. Only these take up connectors.
type Each<'a> = &'a mut dyn FnMut(Owner, Way, &Module);
fn patched(owner: Owner, way: Way, patch: &sound::Patch, f: Each) {
    fn walk(owner: Owner, way: Way, list: &[Module], f: Each) {
        for m in list.iter().filter(|m| m.on && !m.off) {
            f(owner, way, m);
            m.chains.iter().for_each(|c| walk(owner, way, c, f));
        }
    }
    if patch.enabled {
        walk(owner, way, &patch.modules, f);
    }
}
/// Goes to every module of a patch that has a connector.
pub fn nodes(s: &Session, f: &mut dyn FnMut(Owner, Way, &modular::Node, Jack)) {
    let tracks = s.tracks.iter().enumerate();
    for (i, t) in tracks.filter(|(_, t)| !t.lane.rest.track) {
        chains(&t.lane, &mut |way, l| {
            let all = l.modular.connected().filter(|_| !l.rest.patch);
            all.for_each(|(n, jack)| f(Owner::Track(i), way, n, jack));
        });
    }
}
/// To those of a track, also in the chains of its instrument containers.
fn tracked(track: usize, lane: &session::Lane, f: Each) {
    chains(lane, &mut |way, lane| {
        patched(Owner::Track(track), way, &lane.sound, f)
    });
}
/// Goes to a track and to every chain of its containers that plays.
fn chains(lane: &session::Lane, f: &mut dyn FnMut(Way, &session::Lane)) {
    fn walk(way: Way, lane: &session::Lane, f: &mut dyn FnMut(Way, &session::Lane)) {
        f(way, lane);
        // An instrument outside plays instead of the container.
        let rig = lane.rig.as_ref().filter(|_| lane.midi.output.is_none());
        let cells = rig.into_iter().filter(|r| r.plays()).flat_map(|r| &r.cells);
        for c in cells.filter(|c| c.plays()) {
            walk(way.then(c.id), &c.lane, f);
        }
    }
    walk(Way::default(), lane, f);
}
/// To those of a whole project.
pub fn each(s: &Session, f: Each) {
    let tracks = s.tracks.iter().enumerate();
    for (i, t) in tracks.filter(|(_, t)| !t.lane.rest.track) {
        tracked(i, &t.lane, f);
    }
    for b in s.routing.buses.iter().filter(|b| !b.off) {
        patched(Owner::Bus(b.id), Way::default(), &b.effects, f);
    }
}
fn spot(all: &mut Vec<Spot>, rate: Rate) -> impl FnMut(Owner, Way, &Module) + '_ {
    move |owner, way, m| {
        if hardware(m.kind) {
            all.push(Spot::of(owner, way, m, rate));
        }
    }
}
/// Hardware devices of a patch.
pub fn within(owner: Owner, way: Way, patch: &sound::Patch, rate: Rate) -> Vec<Spot> {
    let mut all = vec![];
    patched(owner, way, patch, &mut spot(&mut all, rate));
    all
}
/// Those of a track.
pub fn on_track(track: usize, lane: &session::Lane, rate: Rate) -> Vec<Spot> {
    let mut all = vec![];
    tracked(track, lane, &mut spot(&mut all, rate));
    all
}
/// Those of a whole project, and behind them everything else that hears gear.
pub fn spots(s: &Session) -> Vec<Spot> {
    let (mut all, rate) = (vec![], s.rate);
    each(s, &mut spot(&mut all, rate));
    let tracks = s.tracks.iter().enumerate();
    for (i, t) in tracks.filter(|(_, t)| !t.lane.rest.track) {
        chains(&t.lane, &mut |way, l| {
            let own = (Owner::Track(i), way);
            gauges(&mut all, own, &l.modulation, rate);
            keys(&mut all, own, &l.sound, before::chain(l), rate);
        });
    }
    nodes(s, &mut |owner, way, n, jack| {
        all.extend(n.kind.hears_gear().then(|| Spot {
            owner,
            way,
            seat: Seat::Node,
            module: n.id,
            to: None,
            from: Some(jack),
            late: 0,
            lead: latency(0, rate),
            notes: None,
        }));
    });
    let buses = s.routing.buses.iter().filter(|b| !b.off);
    for b in buses {
        let own = (Owner::Bus(b.id), Way::default());
        gauges(&mut all, own, &b.modulation, rate);
        keys(&mut all, own, &b.effects, before::list(&b.modulation), rate);
    }
    let master = &s.routing.master.modulation;
    let own = (Owner::PROJECT, Way::default());
    gauges(&mut all, own, master, rate);
    keys(&mut all, own, &Default::default(), before::list(master), rate);
    all
}
/// What the user calls a track or a bus.
pub fn name(s: &Session, owner: Owner) -> Option<String> {
    match owner.host() {
        Owner::PROJECT => Some(say("The master").into()),
        Owner::Track(i) => s.tracks.get(i).map(|t| t.lane.name.clone()),
        Owner::Bus(id) => s.routing.bus(id).map(|b| b.name.clone()),
        _ => None,
    }
}
/// The tracks and buses that need hardware, by name and in order. A device that
/// nothing comes back from is silent anywhere.
pub fn needs(s: &Session) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for spot in spots(s).into_iter().filter(|x| x.from.is_some()) {
        let name = name(s, spot.owner);
        all.extend(name.filter(|n| all.last() != Some(n)));
    }
    all
}

/// What a hardware device and the thread that makes the mix share.
pub struct Loop {
    pub spot: Spot,
    /// Frames that the device is late.
    lead: u64,
    /// The first frame that was ever sent. None before this takes part.
    origin: AtomicU64,
    /// The first one of the device whose return is taken, or none yet.
    from: Arc<AtomicU64>,
    /// Somebody takes its returns.
    wired: AtomicBool,
    /// Frames that its track or bus is late in this mix, but for its devices.
    base: AtomicU64,
    now: Arc<AtomicU64>,
    /// The block in which a track that only listens went back for a run-up, and
    /// how far.
    back_in: AtomicU64,
    back_by: AtomicU64,
    /// It has listened up to here.
    mark: AtomicU64,
    sent: Box<[AtomicU64]>,
    back: Box<[AtomicU64]>,
}
fn pack([l, r]: Frame) -> u64 {
    (l.to_bits() as u64) << 32 | r.to_bits() as u64
}
fn unpack(x: u64) -> Frame {
    [f32::from_bits((x >> 32) as u32), f32::from_bits(x as u32)]
}
impl Loop {
    /// It takes part from frame `at` on, unless it does already. What comes
    /// back is counted from frame `from` of the device.
    fn join(&self, at: u64, from: u64) -> bool {
        let fresh = self.origin.load(Relaxed) == u64::MAX;
        if fresh {
            self.origin.store(at, Relaxed);
            self.from.store(from, Relaxed);
        }
        fresh
    }
    pub fn hold(&self, frames: usize) {
        self.base.store(frames as u64, Relaxed);
    }
    /// The first frame that belongs to the song.
    fn first(&self) -> u64 {
        self.origin.load(Relaxed).saturating_add(self.base.load(Relaxed))
    }
    /// Frames sent before the block that is worked on.
    pub fn now(&self) -> u64 {
        let now = self.now.load(Relaxed);
        match self.back_in.load(Relaxed) == now {
            true => now.wrapping_sub(self.back_by.load(Relaxed)),
            false => now,
        }
    }
    /// The track is about to make so many frames ahead of its next ones, which
    /// may be in the middle of a block. What they hear came in before.
    pub fn run_up(&self, frames: u64) {
        let now = self.now.load(Relaxed);
        let part = self.mark.load(Relaxed).wrapping_sub(now);
        let part = if part < BLOCK as u64 { part } else { 0 };
        self.back_by.store(frames.wrapping_sub(part), Relaxed);
        self.back_in.store(now, Relaxed);
    }
    /// What only listens has done so up to frame `at`.
    pub fn heard(&self, at: u64) {
        self.mark.store(at, Relaxed);
    }
    pub fn send(&self, at: u64, x: Frame) {
        self.sent[at as usize % self.sent.len()].store(pack(x), Relaxed);
    }
    /// What frame `at` of the device's output is to be.
    pub fn hear(&self, at: u64) -> Frame {
        match at.checked_sub(self.lead) {
            Some(from) if from >= self.origin.load(Relaxed) => {
                unpack(self.back[from as usize % self.back.len()].load(Relaxed))
            }
            _ => [0.; 2],
        }
    }
}
/// Frames of the timeline that a device is late whose return takes `late` of
/// them at the rate of files.
pub fn latency(late: usize, rate: Rate) -> usize {
    let head = NEAR.get().unwrap_or_else(|| head(rate));
    (rate.of(late.min(LATEST)) + head).next_multiple_of(16)
}

/// All hardware of one playback.
pub struct Bay {
    rate: Rate,
    loops: Vec<Arc<Loop>>,
    pub volts: volts::Volts,
    now: Arc<AtomicU64>,
    /// In the callback of a device: see `near`.
    near: Option<usize>,
}
impl Bay {
    fn new(s: &Session) -> Arc<Self> {
        Self::after(s, None, None)
    }
    /// The one for another version of what an old one was for. What is the same
    /// in both stays as it is, with everything that is on its way.
    pub(in crate::audio) fn after(
        s: &Session,
        old: Option<&Arc<Self>>,
        near: Option<usize>,
    ) -> Arc<Self> {
        let _near = Nearby::enter(near);
        if let Some(old) = old.filter(|o| o.fits(s)) {
            return old.clone();
        }
        let now: Arc<AtomicU64> = old.map_or_else(Default::default, |o| o.now.clone());
        let make = |spot: Spot| {
            let own = old.and_then(|o| o.loops.iter().find(|l| l.spot == spot));
            if let Some(own) = own {
                return own.clone();
            }
            let ring = |n: usize| (0..n).map(|_| AtomicU64::new(0)).collect();
            Arc::new(Loop {
                lead: spot.lead as u64,
                origin: AtomicU64::new(u64::MAX),
                from: Arc::new(AtomicU64::new(u64::MAX)),
                wired: AtomicBool::new(false),
                base: AtomicU64::new(0),
                now: now.clone(),
                back_in: AtomicU64::new(u64::MAX),
                back_by: AtomicU64::new(0),
                mark: AtomicU64::new(0),
                sent: ring(BLOCK * 2),
                back: ring(RING * s.rate.fold()),
                spot,
            })
        };
        Arc::new(Self {
            rate: s.rate,
            loops: spots(s).into_iter().map(make).collect(),
            volts: volts::Volts::after(s, &now, old.map(|o| &o.volts)),
            now,
            near,
        })
    }
    /// So many frames are played before the first is sent.
    pub fn begin(&self, origin: u64) {
        self.now.store(origin, Relaxed);
        for l in &self.loops {
            l.join(origin, 0);
        }
    }
    pub fn find(&self, owner: Owner, way: Way, module: u16) -> Option<Arc<Loop>> {
        self.find_at(owner, way, Seat::Device, module)
    }
    /// The input that devices of a chain listen to.
    pub fn find_key(&self, owner: Owner, way: Way, jack: Jack) -> Option<Arc<Loop>> {
        self.find_at(owner, way, Seat::Key, Jack::code(Some(jack)) as u16)
    }
    pub fn find_at(&self, owner: Owner, way: Way, seat: Seat, id: u16) -> Option<Arc<Loop>> {
        let mut all = self.loops.iter();
        all.find(|l| {
            let s = &l.spot;
            (s.owner, s.way, s.seat, s.module) == (owner, way, seat, id)
        })
        .cloned()
    }
    /// What only listens on a track, with its containers.
    pub fn ears(&self, owner: Owner) -> Vec<Arc<Loop>> {
        let own = |l: &&Arc<Loop>| l.spot.owner == owner && l.spot.seat != Seat::Device;
        self.loops.iter().filter(own).cloned().collect()
    }
    /// Whether anything outside is sent notes.
    pub fn plays(&self) -> bool {
        self.loops.iter().any(|l| l.spot.notes.is_some())
    }
    /// Whether another version of the project can go on with these.
    pub fn fits(&self, s: &Session) -> bool {
        let _near = Nearby::enter(self.near);
        let same = |(a, b): (&Arc<Loop>, &Spot)| a.spot == *b;
        let all = spots(s);
        all.len() == self.loops.len() && self.loops.iter().zip(&all).all(same) && self.volts.fits(s)
    }
    /// Whether anything passes through hardware, besides voltages.
    pub fn sounds(&self) -> bool {
        !self.loops.is_empty()
    }
    /// The strands that its sends go out on.
    pub fn feeds(&self) -> Vec<Feed> {
        strands(self.loops.iter().filter_map(|l| l.spot.to), &self.volts)
    }
    /// Everything in it was there in another one.
    pub fn among(&self, old: &Self) -> bool {
        let there = |l: &Arc<Loop>| old.loops.iter().any(|o| Arc::ptr_eq(l, o));
        self.loops.iter().all(there)
    }
}

fn strands(sends: impl Iterator<Item = Jack>, volts: &volts::Volts) -> Vec<Feed> {
    let mut all: Vec<Feed> = vec![];
    for feed in sends.map(Feed::Send).chain(volts.feeds()) {
        if !all.contains(&feed) {
            all.push(feed);
        }
    }
    all
}
/// The strands that all sends of a project go out on.
pub(in crate::audio) fn feeds(s: &Session) -> Vec<Feed> {
    let volts = volts::Volts::new(s, &Default::default());
    strands(spots(s).into_iter().filter_map(|x| x.to), &volts)
}

thread_local! {
    /// The bay for mixes that are prepared on this thread.
    static BAY: RefCell<Option<Arc<Bay>>> = const { RefCell::new(None) };
    /// The one for the live part, where a mix has one.
    static LIVE: RefCell<Option<Arc<Bay>>> = const { RefCell::new(None) };
}
/// While this lives, the live part of a mix is made on this thread.
pub(in crate::audio) struct Live {
    before: Option<Arc<Bay>>,
    /// Ends with this.
    _near: Nearby,
}
impl Live {
    pub fn enter() -> Self {
        let own = LIVE.with_borrow(Clone::clone);
        let near = own.as_ref().and_then(|b| b.near);
        Self {
            before: BAY.replace(own),
            _near: Nearby::enter(near),
        }
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        BAY.set(self.before.take());
    }
}
/// While this lives, mixes made on this thread are given the hardware.
pub struct Stage([Option<Arc<Bay>>; 2]);
impl Stage {
    pub fn enter(bay: Option<Arc<Bay>>) -> Self {
        Self::both([bay, None])
    }
    /// The same with a live part that has hardware of its own.
    pub(in crate::audio) fn both([bay, live]: [Option<Arc<Bay>>; 2]) -> Self {
        Self([BAY.replace(bay), LIVE.replace(live)])
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let [bay, live] = &mut self.0;
        BAY.set(bay.take());
        LIVE.set(live.take());
    }
}
pub(in crate::audio) fn current() -> Option<Arc<Bay>> {
    BAY.with_borrow(Clone::clone)
}

/// Where the returns of a device come from.
enum Supply {
    Queue {
        rx: Consumer<Frame>,
        convert: Option<Resampler>,
        _plug: Plug,
    },
    File(BufReader<Kept>),
    /// Nothing is connected.
    None,
}
/// A file that several exports may read, each from where it is.
struct Kept(File, u64);
impl Read for Kept {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = std::os::unix::fs::FileExt::read_at(&self.0, buf, self.1)?;
        self.1 += n as u64;
        Ok(n)
    }
}
struct Back {
    of: Arc<Loop>,
    supply: Supply,
    /// Frames that have come back so far.
    got: u64,
    keep: Option<BufWriter<File>>,
}
impl Back {
    fn put(&mut self, x: Frame) {
        self.of.back[self.got as usize % self.of.back.len()].store(pack(x), Relaxed);
        if let Some(file) = self.keep.as_mut().filter(|_| self.got >= self.of.first()) {
            let bytes = x.map(f32::to_le_bytes);
            // A full disk shows in the length of the file.
            let _ = file.write_all(bytes.as_flattened());
        }
        self.got += 1;
    }
    /// Take what has come, up to frame `until`.
    fn pump(&mut self, until: u64) {
        while self.got < until {
            let x = match &mut self.supply {
                Supply::Queue { rx, convert, .. } => match convert {
                    None => rx.pop().ok(),
                    Some(r) => loop {
                        if let Some(x) = r.pull() {
                            break Some(x);
                        }
                        match rx.pop() {
                            Ok(x) => r.push(x),
                            Err(_) => break None,
                        }
                    },
                },
                Supply::File(_) if self.got < self.of.first() => Some([0.; 2]),
                Supply::File(file) => {
                    let mut raw = [[0; 4]; 2];
                    // Behind the end of the pass there was nothing.
                    let _ = file.read_exact(raw.as_flattened_mut());
                    Some(raw.map(f32::from_le_bytes))
                }
                Supply::None => Some([0.; 2]),
            };
            match x {
                Some(x) => self.put(x),
                None => return,
            }
        }
    }
}
/// The hardware of one playback, on the thread that makes its mix.
pub(in crate::audio) struct Crane {
    pub bay: Arc<Bay>,
    backs: Vec<Back>,
    /// Blocks for which a return came too late.
    missed: Arc<AtomicU64>,
    lost: Arc<AtomicU64>,
    /// In the callback, where the device says which frame is next.
    clock: Option<Arc<Stats>>,
    /// Frames of the next step.
    span: usize,
    /// Frames of the device for one of the timeline.
    scale: f64,
}
impl Crane {
    /// Frames of returns that the next block wants of a device.
    fn wants(&self, l: &Loop) -> u64 {
        (self.bay.now.load(Relaxed) + self.span as u64).saturating_sub(l.lead)
    }
    /// The next step is for `span` frames, and the first of them goes out as
    /// frame `sat` of the device, with `ratio` frames of the timeline for each
    /// of it. Only in the callback.
    pub fn next(&mut self, sat: u64, ratio: f64, span: usize) {
        let Some(clock) = &self.clock else { return };
        clock.sit(sat, 0);
        self.span = span;
        let born = clock.born().unwrap_or(sat as i64);
        let at = (sat as i64 - born).max(0) as f64 * ratio;
        let (at, now) = (at.round() as u64, self.bay.now.load(Relaxed));
        // A filter between two rates asks for a frame more or less at times.
        // Anything else is a gap in what was played.
        let slack = if ratio == 1. { 0 } else { BLOCK as u64 };
        if at.abs_diff(now) > slack {
            self.bay.now.store(at, Relaxed);
        }
        self.join();
    }
    /// What is new takes part from here on.
    fn join(&mut self) {
        let now = self.bay.now.load(Relaxed);
        for b in &mut self.backs {
            if b.of.join(now, (now as f64 * self.scale).round() as u64) {
                b.got = now;
            }
        }
    }
    /// Go on with what is the same in a graph before.
    pub fn take_over(&mut self, old: &mut Self) {
        // The sum of both fits in, as it was made for all that is there.
        for i in (0..old.backs.len()).rev() {
            let of = &old.backs[i].of;
            if self.bay.loops.iter().any(|l| Arc::ptr_eq(l, of)) {
                self.backs.push(old.backs.swap_remove(i));
            }
        }
        if self.clock.is_some() == old.clock.is_some() {
            std::mem::swap(&mut self.missed, &mut old.missed);
            std::mem::swap(&mut self.lost, &mut old.lost);
        }
    }
    /// What is made from here on is never heard, so nothing comes back for it.
    /// Returns what `resume` has to be told.
    pub fn pause(&self) -> u64 {
        self.bay.now.swap(0, Relaxed)
    }
    /// It is heard again, and what was sent in between is forgotten.
    pub fn resume(&self, now: u64) {
        for l in &self.bay.loops {
            l.sent.iter().for_each(|x| x.store(0, Relaxed));
        }
        self.bay.now.store(now, Relaxed);
    }
    /// Take what has come back. True if the next block can be made with it.
    pub fn ready(&mut self) -> bool {
        let mut all = true;
        for i in 0..self.backs.len() {
            let wants = self.wants(&self.backs[i].of);
            let b = &mut self.backs[i];
            // Everything there is, but never more than the ring can hold.
            b.pump(match b.supply {
                Supply::Queue { .. } => wants + (b.of.back.len() / 2) as u64,
                _ => wants,
            });
            all &= b.got >= wants;
        }
        all
    }
    /// Go ahead with the next block, with silence for what is not there.
    pub fn before(&mut self) {
        if self.ready() {
            return;
        }
        self.missed.fetch_add(1, Relaxed);
        for b in &self.backs {
            for at in b.got..self.wants(&b.of) {
                b.of.back[at as usize % b.of.back.len()].store(0, Relaxed);
            }
        }
    }
    /// A block of so many frames is made.
    pub fn after(&mut self, frames: usize) {
        self.bay.now.fetch_add(frames as u64, Relaxed);
    }
    /// Add what leaves on a strand with the last `frames`, which are no more than
    /// a block.
    pub fn feed(&self, feed: Feed, frames: usize, out: &mut [Frame]) {
        match feed {
            Feed::Send(jack) => self.sent(jack, frames, out),
            Feed::Volts(jack) => self.volts(jack, frames, out),
            _ => {}
        }
    }
    /// Add what was sent to a connector in the last block of `frames`.
    pub fn sent(&self, jack: Jack, frames: usize, out: &mut [Frame]) {
        let from = self.bay.now.load(Relaxed) - frames as u64;
        self.bay.volts.sounds(jack, from, &mut out[..frames]);
        for l in self.bay.loops.iter().filter(|l| l.spot.to == Some(jack)) {
            for (i, y) in out[..frames].iter_mut().enumerate() {
                let at = (from + i as u64) as usize % l.sent.len();
                let x = unpack(l.sent[at].swap(0, Relaxed));
                y[0] += x[0];
                y[1] += x[1];
            }
        }
    }
    /// Add the voltages for a connector that belong to the last block.
    pub fn volts(&self, jack: Jack, frames: usize, out: &mut [Frame]) {
        let from = self.bay.now.load(Relaxed) - frames as u64;
        self.bay.volts.take(jack, from, &mut out[..frames]);
    }
}
impl Drop for Crane {
    fn drop(&mut self) {
        self.missed.fetch_add(self.lost.load(Relaxed), Relaxed);
        for b in &mut self.backs {
            if let Some(file) = &mut b.keep {
                let _ = file.flush();
            }
        }
    }
}

/// Returns that a pass in real time has kept, in the order of `spots`.
pub struct Print {
    files: Vec<(Spot, File)>,
    rate: Rate,
    trouble: Arc<AtomicU64>,
}
impl Print {
    /// Files for the hardware of a project, still empty.
    pub fn new(s: &Session, dir: &Path) -> Result<Self> {
        let file = |spot| Ok((spot, tempfile::tempfile_in(dir)?));
        Ok(Self {
            files: spots(s).into_iter().map(file).collect::<Result<_>>()?,
            rate: s.rate,
            trouble: Default::default(),
        })
    }
    /// Blocks in which something came too late. A pass with any of them is not
    /// what the hardware has played.
    pub fn trouble(&self) -> u64 {
        self.trouble.load(Relaxed)
    }
    /// Whether something still came back when the pass ended, so that more of it
    /// would have followed.
    pub fn rings(&self) -> bool {
        let loud = |file: &File| -> std::io::Result<bool> {
            let end = file.metadata()?.len();
            let mut last = vec![0; end.min(self.rate.u64() / 10 * 8) as usize];
            let from = end - last.len() as u64;
            std::os::unix::fs::FileExt::read_exact_at(file, &mut last, from)?;
            let mut all = last.as_chunks::<4>().0.iter();
            Ok(all.any(|x| f32::from_le_bytes(*x).abs() > 1e-5))
        };
        self.files.iter().any(|f| loud(&f.1).unwrap_or(false))
    }
    pub fn fits(&self, s: &Session) -> bool {
        let all = spots(s);
        let own = self.files.iter().map(|f| &f.0);
        self.rate == s.rate && all.len() == self.files.len() && own.eq(&all)
    }
    /// What one track has got, for a project with only that on it.
    #[cfg(test)]
    pub fn part(&self, from: Owner, to: Owner) -> Result<Self> {
        let mine = self.files.iter().filter(|f| f.0.owner == from);
        let copy = |(spot, file): &(Spot, File)| {
            let owner = to;
            Ok((
                Spot {
                    owner,
                    ..spot.clone()
                },
                file.try_clone()?,
            ))
        };
        Ok(Self {
            files: mine.map(copy).collect::<Result<_>>()?,
            rate: self.rate,
            trouble: self.trouble.clone(),
        })
    }
    /// The hardware of a mix that is made from the kept returns.
    fn crane(&self, s: &Session) -> Result<Crane> {
        ensure!(self.fits(s), "The hardware of this project has changed");
        let bay = Bay::new(s);
        let mut backs = vec![];
        for (l, (_, file)) in bay.loops.iter().zip(&self.files) {
            let file = Kept(file.try_clone()?, 0);
            backs.push(Back {
                of: l.clone(),
                supply: Supply::File(BufReader::with_capacity(1 << 16, file)),
                got: 0,
                keep: None,
            });
        }
        bay.begin(0);
        Ok(Crane {
            bay,
            backs,
            missed: Default::default(),
            lost: Default::default(),
            clock: None,
            span: BLOCK,
            scale: 1.,
        })
    }
}
thread_local! {
    /// Returns for exports that are made on this thread.
    static PRINT: RefCell<Option<Arc<Print>>> = const { RefCell::new(None) };
}
/// Run an export with the returns of a pass in real time.
pub fn printed<T>(print: Option<Arc<Print>>, f: impl FnOnce() -> T) -> T {
    struct Back(Option<Arc<Print>>);
    impl Drop for Back {
        fn drop(&mut self) {
            PRINT.set(self.0.take());
        }
    }
    let _back = Back(PRINT.replace(print));
    f()
}
/// Do something with the returns of track `from` as those of the only track.
#[cfg(test)]
pub(in crate::audio) fn solo<T>(from: usize, f: impl FnOnce() -> T) -> Result<T> {
    let print = PRINT.with_borrow(Clone::clone);
    let part = print.map(|p| p.part(Owner::Track(from), Owner::Track(0)));
    Ok(printed(part.transpose()?.map(Arc::new), f))
}
/// The hardware for an export. An error names what it cannot do without.
pub(in crate::audio) fn offline(s: &Session) -> Result<Option<Crane>> {
    let names = needs(s);
    if names.is_empty() {
        return Ok(None);
    }
    let print = PRINT.with_borrow(Clone::clone);
    match print.filter(|p| p.fits(s)) {
        Some(print) => print.crane(s).map(Some),
        None => bail!(counted!(
            names.len(),
            "{names} uses hardware, which only plays in real time. Run a real-time pass first",
            "{names} use hardware, which only plays in real time. Run a real-time pass first",
            names = names.join(", ")
        )),
    }
}

/// How the hardware of a mix is connected.
pub(in crate::audio) struct Plan<'a> {
    pub rig: &'a Rig,
    /// Of the device.
    pub rate: u32,
    pub print: Option<&'a Print>,
}
/// Connect the hardware of a project to an open device.
pub(in crate::audio) fn connect(
    s: &Session,
    plan: &Plan,
    player: &Arc<Stats>,
) -> Result<(Crane, Vec<Holes>)> {
    let bay = Bay::new(s);
    let (crane, holes) = join(&bay, plan, player, false)?;
    let missed = &crane.missed;
    missed.store(0, Relaxed);
    Ok((crane, holes))
}
/// Connect what is new in a bay. The rest of it comes from the crane before.
/// `clock` is where the device tells of its frames: the playback, or where the
/// callback itself works on it, something that only its crane tells.
pub(in crate::audio) fn join(
    bay: &Arc<Bay>,
    plan: &Plan,
    clock: &Arc<Stats>,
    near: bool,
) -> Result<(Crane, Vec<Holes>)> {
    let Plan { rig, rate, print } = *plan;
    let lost: Arc<AtomicU64> = Default::default();
    let mut backs = Vec::with_capacity(bay.loops.len());
    let mut holes = vec![];
    for (i, l) in bay.loops.iter().enumerate() {
        if l.wired.swap(true, Relaxed) {
            continue;
        }
        let channels = match l.spot.from {
            Some(_) => rig.input()?.channels,
            None => 0,
        };
        // A project may come from a machine with more inputs.
        let supply = match l.spot.from.filter(|j| j.there(channels)) {
            None => Supply::None,
            Some(jack) => {
                let own = bay.rate.u64();
                let scale = |n: usize| (n as u64 * rate as u64).div_ceil(own) as usize;
                let late = l.spot.late as f64 * rate as f64 / Rate::FILE.f64();
                let (plug, rx, tell) = rig.give_back(
                    [jack.first(), jack.last()],
                    late.round() as usize,
                    scale(l.back.len()),
                    (clock, l.from.clone()),
                    lost.clone(),
                )?;
                holes.push(tell);
                Supply::Queue {
                    rx,
                    convert: Resampler::new(rate, bay.rate.hz()),
                    _plug: plug,
                }
            }
        };
        let keep = match print.and_then(|p| p.files.get(i)) {
            Some((_, file)) => {
                let mut file = file.try_clone()?;
                file.set_len(0)?;
                file.seek(SeekFrom::Start(0))?;
                Some(BufWriter::with_capacity(1 << 16, file))
            }
            None => None,
        };
        backs.push(Back {
            of: l.clone(),
            supply,
            got: 0,
            keep,
        });
    }
    let crane = Crane {
        bay: bay.clone(),
        backs,
        missed: print.map_or_else(Default::default, |p| p.trouble.clone()),
        lost,
        clock: near.then(|| clock.clone()),
        span: BLOCK,
        scale: f64::from(rate) / bay.rate.f64(),
    };
    Ok((crane, holes))
}
