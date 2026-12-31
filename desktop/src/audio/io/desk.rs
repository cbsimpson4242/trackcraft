// SPDX-License-Identifier: GPL-3.0-or-later
//! What one playback takes to the device beside the mix: a strand for every
//! connector that tracks and buses play to, and one for each that hardware is
//! sent to. The mixing thread fills them behind the master, the taps of
//! recordings and the meters, so nothing of it is ever part of the mix.
use super::{
    bay::{self, Bay, Crane, Print},
    rig::Holes,
    *,
};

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
fn wired(s: &Session) -> bool {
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
    crane: Option<Crane>,
    bay: Option<Arc<Bay>>,
    holes: Vec<Holes>,
}
impl Desk {
    /// For a device with nothing but one stereo output.
    pub fn plain(s: &Session) -> Self {
        Self {
            rate: s.rate,
            feeds: vec![Feed::Master],
            stats: Default::default(),
            ports: ports(s),
            fold: true,
            crane: None,
            bay: None,
            holes: vec![],
        }
    }
    /// The same for another playback that goes on in the same queue, if it can.
    pub fn twin(&self, s: &Session) -> Option<Self> {
        (!self.bound() && self.fits(s)).then(|| Self {
            rate: s.rate,
            feeds: self.feeds.clone(),
            stats: Default::default(),
            ports: self.ports.clone(),
            fold: self.fold,
            crane: None,
            bay: None,
            holes: vec![],
        })
    }
    /// Hand the cue on beside the mix.
    pub fn part_cue(&mut self) {
        self.feeds.extend([Feed::Cue, Feed::Blend]);
    }
    /// For a shared device, with the hardware that hangs on it. What is only a
    /// preview goes where the cue goes, whatever its outputs are.
    fn shared(s: &Session, rig: &Rig, rate: u32, roll: &takes::Roll) -> Result<Self> {
        let print = roll.print.as_deref();
        let mut desk = Self::plain(s);
        if roll.phones.preview {
            desk.feeds = vec![Feed::Cue];
        } else {
            desk.fold = false;
            desk.part_cue();
            desk.feeds.extend(desk.ports.iter().map(|j| Feed::Port(*j)));
        }
        if wired(s) {
            let (crane, holes) = bay::connect(s, rig, rate, &desk.stats, print)?;
            desk.feeds.extend(crane.bay.feeds());
            desk.bay = Some(crane.bay.clone());
            (desk.crane, desk.holes) = (Some(crane), holes);
        }
        ensure!(
            desk.feeds.len() < wiring::STRANDS,
            "This project uses too many outputs at once"
        );
        Ok(desk)
    }
    /// Mixes that this thread makes now get the hardware.
    pub fn enter(&self) -> bay::Stage {
        bay::Stage::enter(self.bay.clone())
    }
    /// Hardware takes part, in step with the queue.
    pub fn bound(&self) -> bool {
        self.bay.is_some()
    }
    /// Something has to come back in time.
    fn returns(&self) -> bool {
        self.bay.as_ref().is_some_and(|b| b.sounds())
    }
    /// Whether another version of the project can go on with the same strands.
    pub fn fits(&self, s: &Session) -> bool {
        let hardware = match &self.bay {
            Some(bay) => bay.fits(s),
            None => self.fold || !wired(s),
        };
        self.ports == ports(s) && hardware
    }
    /// Give the hardware to a mix. Returns the frames at the end of the count-in
    /// that it takes to fill the ways out and back, and the whole count-in.
    pub fn begin(&mut self, graph: &mut Graph, intro: u64) -> (u64, u64) {
        let Some(crane) = self.crane.take() else {
            return (0, intro);
        };
        let lead = graph.lead() as u64;
        // A note at the very start has to get to its port before it is due.
        let early = if crane.bay.plays() { self.rate.long(NOTICE) } else { 0 };
        // Nor is a voltage lost that a late plug-in has made ahead of it.
        let wired = graph.sources.iter().filter(|s| !s.hubs.is_empty());
        let ahead = wired.map(|s| s.ahead()).max().unwrap_or(0);
        let whole = intro.max(lead + early.max(ahead));
        crane.bay.begin(whole - lead);
        graph.crane = Some(crane);
        (lead, whole)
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
        let stepped = std::mem::take(&mut graph.stepped);
        for (feed, buf) in self.feeds.iter().zip(&mut self.bufs) {
            buf.fill([0.; 2]);
            match *feed {
                Feed::Cue => buf[..frames].copy_from_slice(&heard.cue[..frames]),
                Feed::Blend => buf[..frames].copy_from_slice(&heard.blend[..frames]),
                Feed::Port(jack) if !count => graph.port(jack, &mut buf[..frames]),
                Feed::Send(jack) => {
                    if let Some(crane) = graph.crane.as_ref().filter(|_| stepped > 0) {
                        crane.sent(jack, stepped, buf);
                    }
                }
                Feed::Volts(jack) => {
                    if let Some(crane) = graph.crane.as_ref().filter(|_| stepped > 0) {
                        crane.volts(jack, stepped, buf);
                    }
                }
                _ => {}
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
        let desk = Desk::shared(s, rig, shape.rate, &roll)?;
        ensure!(
            !desk.returns() || shape.block as usize <= bay::BLOCKS * speed(shape.rate),
            "Hardware devices need a smaller buffer: {} samples at most",
            bay::BLOCKS * speed(shape.rate)
        );
        let buffer = shape.block as usize * 4;
        let (mut p, mut speaker) =
            Self::prime_on(s, start, cycle, shape.rate, buffer, opening, roll, desk)?;
        let feeds = p.desk.feeds.clone();
        speaker.cue = rig::Player::joins(&feeds);
        p.hand = Some(speaker.relayed(shape.rate, buffer));
        let holes = std::mem::take(&mut p.desk.holes);
        p.plug = Some(rig.play(speaker, feeds, true, holes)?);
        Ok(p)
    }
    /// Its place on the device, for whoever has to tell it from others.
    #[cfg(test)]
    pub(in crate::audio) fn plug(&self) -> Option<&rig::Plug> {
        self.plug.as_ref()
    }
}
