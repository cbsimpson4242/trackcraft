// SPDX-License-Identifier: GPL-3.0-or-later
//! What one playback takes to the device beside the mix: a strand for every
//! connector that tracks and buses play to, and one for each that hardware is
//! sent to. The mixing thread fills them behind the master, the taps of
//! recordings and the meters, so nothing of it is ever part of the mix.
use super::{
    bay::{self, Bay, Crane},
    rig::{Holes, Shape},
    *,
};
use std::cell::{Cell, RefCell};

/// Frames between the start of a playback and the first note for hardware.
const NOTICE: u64 = 4096;

/// The connectors that anything in a project plays to, in order. What is
/// deactivated plays to none.
pub fn ports(s: &Session) -> Vec<Jack> {
    let tracks = s.tracks.iter().filter(|t| !t.lane.rest.track);
    let tracks = tracks.map(|t| t.lane.routing.output);
    let buses = s.routing.buses.iter().filter(|b| !b.off);
    let buses = buses.map(|b| b.output);
    let mut all: Vec<Jack> = tracks
        .chain(buses)
        .filter_map(|o| match o {
            routing::Output::Port(jack) => Some(jack),
            _ => None,
        })
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// Whether any device of a project reaches out of the computer.
pub fn wired(s: &Session) -> bool {
    !bay::spots(s).is_empty() || !volts::leads(s).is_empty()
}

pub(in crate::audio) struct Desk {
    /// Of the mix.
    rate: Rate,
    pub feeds: Vec<Feed>,
    pub stats: Arc<Stats>,
    ports: Vec<Jack>,
    /// Nobody takes strands apart, so everything is heard in one.
    fold: bool,
    gear: Option<Gear>,
    /// The hardware of the whole mix or of the rest, and that of the live part.
    bays: RefCell<[Option<Arc<Bay>>; 2]>,
    /// The same until the graphs have it.
    cranes: [Option<Crane>; 2],
    holes: Vec<Holes>,
    /// The mix is made in two parts.
    parted: Cell<bool>,
    /// The song stands still, and the rest of it is not mixed.
    stands: bool,
}
/// How hardware is reached from a playback.
#[derive(Clone)]
struct Gear {
    rig: Rig,
    /// Of the device.
    rate: u32,
    /// Frames of the mix that the device asks for at a time.
    block: usize,
    print: Option<Arc<bay::Print>>,
    /// Where the callback says which frame of the device the live part is at.
    clock: Arc<Stats>,
}
impl Gear {
    fn plan(&self) -> bay::Plan<'_> {
        bay::Plan {
            rig: &self.rig,
            rate: self.rate,
            print: self.print.as_deref(),
        }
    }
    /// Connect what the live part has, as far as it was not there before.
    fn near(&self, s: &Session, old: Option<&Arc<Bay>>) -> Result<Option<(Arc<Bay>, Crane)>> {
        if !wired(s) {
            return Ok(None);
        }
        let bay = Bay::after(s, old, Some(bay::near(self.block)));
        // It counts the frames of the device itself and needs no word of gaps.
        // A pass that keeps the returns is never played live.
        let plan = bay::Plan {
            print: None,
            ..self.plan()
        };
        let (crane, _) = bay::join(&bay, &plan, &self.clock, true)?;
        Ok(Some((bay, crane)))
    }
}
/// The hardware of other graphs for a song that goes on.
pub(in crate::audio) struct Wires {
    bays: [Option<Arc<Bay>>; 2],
    pub cranes: [Option<Crane>; 2],
}
impl Desk {
    /// For a device with nothing but one stereo output.
    pub fn plain(s: &Session) -> Self {
        Self {
            rate: s.chosen,
            feeds: vec![Feed::Master],
            stats: Default::default(),
            ports: ports(s),
            fold: true,
            gear: None,
            bays: Default::default(),
            cranes: [None, None],
            holes: vec![],
            parted: Cell::new(false),
            stands: false,
        }
    }
    /// The same for another playback that goes on in the same queue, if it can.
    /// What is played live keeps its hardware if it sounds `on`.
    pub fn twin(&self, s: &Session, on: bool) -> Option<Self> {
        self.carries(s).then(|| Self {
            rate: s.chosen,
            feeds: self.feeds.clone(),
            stats: Default::default(),
            ports: self.ports.clone(),
            fold: self.fold,
            gear: self.gear.clone().map(|g| match on {
                true => g,
                false => Gear {
                    clock: Default::default(),
                    ..g
                },
            }),
            bays: RefCell::new([None, self.near().filter(|_| on)]),
            cranes: [None, None],
            holes: vec![],
            parted: Cell::new(false),
            stands: false,
        })
    }
    fn near(&self) -> Option<Arc<Bay>> {
        self.bays.borrow()[1].clone()
    }
    /// Hand the cue on beside the mix.
    pub fn part_cue(&mut self) {
        self.feeds.extend([Feed::Cue, Feed::Blend]);
    }
    /// For a shared device, with the hardware that hangs on it.
    fn shared(s: &Session, rig: &Rig, shape: Shape, roll: &takes::Roll) -> Result<Self> {
        let mut desk = Self::plain(s);
        desk.fold = false;
        desk.part_cue();
        desk.feeds.extend(desk.ports.iter().map(|j| Feed::Port(*j)));
        if wired(s) {
            desk.feeds.extend(bay::feeds(s));
            let block = shape.block as u64 * s.chosen.u64();
            desk.gear = Some(Gear {
                rig: rig.clone(),
                rate: shape.rate,
                block: block.div_ceil(u64::from(shape.rate)) as usize,
                print: roll.print.clone(),
                clock: Default::default(),
            });
        }
        ensure!(
            desk.feeds.len() < wiring::STRANDS,
            "This project uses too many outputs at once"
        );
        Ok(desk)
    }
    /// Mixes that this thread makes now get the hardware.
    pub fn enter(&self) -> bay::Stage {
        bay::Stage::both(self.bays.borrow().clone())
    }
    /// Connect the hardware of a project that is played in these parts, or as a
    /// whole. `stands` if the song does.
    pub fn wire(&mut self, s: &Session, parts: Option<&[Session; 2]>, stands: bool) -> Result<()> {
        (self.stands, self.parted) = (stands, Cell::new(parts.is_some()));
        let Some(gear) = &self.gear else {
            return Ok(());
        };
        let rest = parts.map_or(s, |p| &p[0]);
        let far = match wired(rest) && !stands {
            true => Some(bay::connect(rest, &gear.plan(), &self.stats)?),
            false => None,
        };
        let old = self.near();
        let near = parts.map(|p| gear.near(&p[1], old.as_ref())).transpose()?.flatten();
        let (far, holes) = far.unzip();
        self.holes = holes.unwrap_or_default();
        let (near, crane) = near.unzip();
        *self.bays.get_mut() = [far.as_ref().map(|c| c.bay.clone()), near];
        self.cranes = [far, crane];
        Ok(())
    }
    /// The same for a song that goes on, which cannot get any more hardware but
    /// for what is played live. None if it would have to.
    pub fn rewire(&self, parts: &[Session; 2]) -> Result<Option<Wires>> {
        let Some(gear) = &self.gear else {
            return Ok(Some(Wires {
                bays: [None, None],
                cranes: [None, None],
            }));
        };
        let [old, near] = self.bays.borrow().clone();
        let rest = match &old {
            Some(old) => {
                let bay = Bay::after(&parts[0], Some(old), None);
                if !bay.among(old) {
                    return Ok(None);
                }
                let (crane, _) = bay::join(&bay, &gear.plan(), &self.stats, false)?;
                Some((bay, crane))
            }
            None if self.stands || !wired(&parts[0]) => None,
            None => return Ok(None),
        };
        let live = gear.near(&parts[1], near.as_ref())?;
        let ((a, x), (b, y)) = (rest.unzip(), live.unzip());
        Ok(Some(Wires {
            bays: [a, b],
            cranes: [x, y],
        }))
    }
    /// Mixes that this thread makes now get that hardware.
    pub fn stage(&self, wires: &Wires) -> bay::Stage {
        bay::Stage::both(wires.bays.clone())
    }
    /// The song goes on with it.
    pub fn take(&self, wires: Wires) {
        *self.bays.borrow_mut() = wires.bays;
        self.parted.set(true);
    }
    /// Hardware takes part, in step with the queue.
    pub fn bound(&self) -> bool {
        self.gear.is_some()
    }
    /// It is in step with what the thread of the mix makes.
    pub fn ahead(&self) -> bool {
        self.bays.borrow()[0].is_some()
    }
    /// Something has to come back in time.
    fn returns(&self) -> bool {
        self.bays.borrow().iter().flatten().any(|b| b.sounds())
    }
    /// Whether another version of the project can go on with the same strands.
    pub fn fits(&self, s: &Session) -> bool {
        match &self.bays.borrow()[0] {
            Some(bay) if !self.parted.get() => self.ports == ports(s) && bay.fits(&s.at_own()),
            _ => self.carries(s),
        }
    }
    /// Whether everything that leaves a project has a strand here.
    pub fn carries(&self, s: &Session) -> bool {
        let here = |f: &Feed| self.feeds.contains(f);
        let hardware = match self.gear {
            Some(_) => bay::feeds(s).iter().all(here),
            None => self.fold || !wired(s),
        };
        self.ports == ports(s) && hardware
    }
    /// Give the hardware to a mix. Returns the frames at the end of the count-in
    /// that it takes to fill the ways out and back, and the whole count-in.
    pub fn begin(
        &mut self,
        graph: &mut Graph,
        live: Option<&mut Graph>,
        intro: u64,
    ) -> (u64, u64) {
        let (mut lead, mut early, mut ahead) = (0, 0, 0);
        let [far, near] = std::mem::take(&mut self.cranes);
        for (g, crane) in [(Some(&mut *graph), &far), (live, &near)] {
            let Some((g, crane)) = g.zip(crane.as_ref()) else {
                continue;
            };
            lead = lead.max(g.lead() as u64);
            // A note at the very start has to get to its port before it is due.
            if crane.bay.plays() {
                early = self.rate.long(NOTICE);
            }
            // Nor is a voltage lost that a late plug-in has made ahead of it.
            let wired = g.sources.iter().filter(|s| !s.hubs.is_empty());
            ahead = wired.map(|s| s.ahead()).fold(ahead, u64::max);
        }
        let whole = match self.stands {
            true => intro,
            false => intro.max(lead + early.max(ahead)),
        };
        let own = graph.lead() as u64;
        self.cranes[1] = near;
        let Some(crane) = far else {
            return (0, whole);
        };
        crane.bay.begin(whole - own);
        graph.crane = Some(crane);
        (own, whole)
    }
    /// The hardware for the live part.
    pub fn crane(&mut self) -> Option<Crane> {
        self.cranes[1].take()
    }
    /// Where the device tells about gaps.
    pub fn holes(&mut self) -> Vec<Holes> {
        std::mem::take(&mut self.holes)
    }
    /// Frames of the device that the queue holds.
    pub fn room(&self, rate: u32, buffer: usize) -> usize {
        let least = bay::QUEUE * speed(rate);
        match self.returns() {
            // They have to do so while the queue plays.
            true => least,
            false => least.max(buffer * 4),
        }
    }
    pub fn strands(&self, rate: u32) -> Strands {
        let feeds = self.feeds[1..].to_vec();
        let own = self.rate.hz();
        Strands {
            bufs: vec![[[0.; 2]; BLOCK]; feeds.len()],
            convert: feeds.iter().map(|_| Resampler::new(own, rate)).collect(),
            fold: if self.fold {
                self.ports.clone()
            } else {
                vec![]
            },
            feeds,
        }
    }
}

/// The strands behind the master, on the mixing thread.
pub(in crate::audio) struct Strands {
    feeds: Vec<Feed>,
    bufs: Vec<[Frame; BLOCK]>,
    convert: Vec<Option<Resampler>>,
    fold: Vec<Jack>,
}
impl Strands {
    /// How many there are.
    pub fn len(&self) -> usize {
        self.feeds.len()
    }
    /// Whether the cue has a strand of its own.
    pub fn apart(&self) -> bool {
        self.feeds.contains(&Feed::Cue)
    }
    /// On a single output, what plays to others is heard with the mix.
    pub fn fold(&self, graph: &Graph, mix: &mut [Frame]) {
        for jack in &self.fold {
            graph.port(*jack, mix);
        }
    }
    /// Fill them with what goes along with `frames` of the mix, or only with
    /// what goes out ahead of it during a count-in.
    pub fn gather(
        &mut self,
        graph: &mut Graph,
        count: bool,
        heard: &phones::Phones,
        frames: usize,
    ) {
        for (feed, buf) in self.feeds.iter().zip(&mut self.bufs) {
            buf.fill([0.; 2]);
            match *feed {
                Feed::Cue => buf[..frames].copy_from_slice(&heard.cue[..frames]),
                Feed::Blend => buf[..frames].copy_from_slice(&heard.blend[..frames]),
                _ => {}
            }
        }
        self.gather_more(graph, count, frames);
    }
    /// Add what leaves from a graph with these frames by ways of its own.
    pub fn gather_more(&mut self, graph: &mut Graph, count: bool, frames: usize) {
        let stepped = std::mem::take(&mut graph.unsent).min(BLOCK);
        for (feed, buf) in self.feeds.iter().zip(&mut self.bufs) {
            if let (Feed::Port(jack), false) = (*feed, count) {
                graph.port(jack, &mut buf[..frames]);
            }
            if let Some(crane) = graph.crane.as_ref().filter(|_| stepped > 0) {
                crane.feed(*feed, stepped, buf);
            }
            if let (Feed::Send(_) | Feed::Volts(_), Some(joint)) = (*feed, &graph.joint) {
                joint.send(*feed, &mut buf[..frames]);
            }
        }
    }
    /// Frame `i` of each, where the device runs at the rate of the timeline.
    pub fn each(&self, i: usize, mut f: impl FnMut(Frame)) {
        self.bufs.iter().for_each(|b| f(b[i]));
    }
    pub fn push(&mut self, i: usize) {
        for (convert, buf) in self.convert.iter_mut().zip(&self.bufs) {
            convert.iter_mut().for_each(|c| c.push(buf[i]));
        }
    }
    /// The next converted frame of each. All converters are in step.
    pub fn pull(&mut self, mut f: impl FnMut(Frame)) {
        let all = self.convert.iter_mut().flatten();
        all.for_each(|c| f(c.pull().unwrap_or_default()));
    }
    pub fn flush(&mut self, mut f: impl FnMut(Frame)) {
        let all = self.convert.iter_mut().flatten();
        all.for_each(|c| f(c.flush().unwrap_or_default()));
    }
}

impl Graph {
    /// Connect the devices that stand for hardware, if there is any to reach.
    pub(in crate::audio) fn plug_in(&mut self) {
        let lead = self.lead() as i64;
        for s in &mut self.sources {
            s.each(Way::default(), &mut |way, s| {
                for tap in &mut s.outboard {
                    // A note has to leave as much earlier as the mix is behind,
                    // but what comes back waits for no device ahead of it.
                    tap.early = lead - s.rack.before(tap.module()) as i64;
                    tap.way = way;
                }
            });
        }
        let Some(bay) = bay::current() else { return };
        for (i, s) in self.sources.iter_mut().enumerate() {
            let owner = automation::Owner::Track(i);
            // A plug-in with a latency has its whole track read ahead.
            let lead = lead + s.ahead() as i64;
            s.hubs = bay.volts.of(owner);
            s.gauges = bay.ears(owner);
            s.each(Way::default(), &mut |way, s| {
                s.synth
                    .plug(owner, way, &bay, lead as usize, s.rack.lateness());
                s.rack.plug(owner, way, &bay, lead as usize);
                s.asides_mut().for_each(|a| a.plug(owner, way, &bay));
                if let Some(m) = &mut s.modulation {
                    m.plug(owner, way, &bay);
                }
            });
        }
        if let Some(router) = &mut self.router {
            router.plug(&bay, lead as usize);
        }
        if let Some(m) = &mut self.desk.engine {
            m.plug(automation::Owner::PROJECT, Way::default(), &bay);
        }
    }
    /// The next block cannot be made yet, because its returns are on their way.
    pub(in crate::audio) fn wanting(&mut self) -> bool {
        self.crane.as_mut().is_some_and(|c| !c.ready())
    }
    /// Run one of the blocks that the mix is behind, ahead of the first one.
    pub(in crate::audio) fn prime(&mut self) -> Result<()> {
        let mut out = [[0.; 2]; BLOCK];
        let early = self.stride(&mut out)?;
        debug_assert!(early.is_none());
        Ok(())
    }
    /// Add what tracks and buses play to a connector to `out`.
    pub(in crate::audio) fn port(&self, jack: Jack, out: &mut [Frame]) {
        let Some(router) = &self.router else { return };
        for i in (0..router.len()).filter(|&i| router.port(i) == Some(jack)) {
            for (y, x) in out.iter_mut().zip(router.stem(i).chunks_exact(2)) {
                y[0] += x[0];
                y[1] += x[1];
            }
        }
    }
}

impl Playback {
    /// Play on a shared device, with everything that its channels are for.
    pub fn on(
        rig: &Rig,
        s: &Session,
        start: u64,
        cycle: bool,
        opening: performance::Opening,
        roll: takes::Roll,
    ) -> Result<Self> {
        let shape = rig.output()?;
        let desk = Desk::shared(s, rig, shape, &roll)?;
        ensure!(
            bay::spots(s).is_empty() || shape.block as usize <= bay::BLOCKS * speed(shape.rate),
            "Hardware devices need a smaller buffer: {} samples at most",
            bay::BLOCKS * speed(shape.rate)
        );
        let buffer = shape.block as usize * 4;
        let (mut p, mut speaker) =
            Self::prime_on(s, start, cycle, shape.rate, buffer, opening, roll, desk)?;
        let feeds = p.desk.feeds.clone();
        speaker.cue = rig::Player::joins(&feeds);
        p.hand = Some(speaker.relayed(shape.rate, buffer));
        let holes = p.desk.holes();
        p.plug = Some(rig.play(speaker, feeds, true, holes)?);
        Ok(p)
    }
}
