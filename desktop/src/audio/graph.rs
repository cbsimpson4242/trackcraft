// SPDX-License-Identifier: GPL-3.0-or-later
//! One block of the mix as units that several threads can share.
//!
//! What has to wait for what, within a block:
//!
//! - A track waits for nobody. Its clips, notes, instrument, devices and
//!   inserts are one unit, and so are the modulators of all of these, down to
//!   those of single voices. A modular patch that listens to another track, a
//!   follower that does, and devices and plug-ins with a sidechain hear the
//!   block before this one, which is copied to them before the units start or
//!   after they are done. So is what a plug-in instrument gives to tracks of
//!   their own. So they line up in the same way for any number of threads, and
//!   with one.
//! - The numbered groups add up the tracks in them, and turn down the ducked.
//! - A track with a sidechain key gets its dynamics after the key is finished.
//! - A bus waits for everything that is sent or put out to it, and its key. The
//!   bus of a folder waits for all that is in the folder. Modulators of a bus
//!   are worked out in its unit.
//!
//! Units leave what they made in places of their own. Each sum is made by one
//! thread, always in the same order, so the mix is the same bit by bit
//! whatever the number of threads and whoever is first. `Graph::step` remains
//! what one thread does on its own, and the measure for all of this. While a
//! playback has little to do, the audio thread does the units alone.
use super::{
    routing::beat::Beat,
    pool::{Lent, Tasks, MOST},
    routing::{self, shared::Ways},
    *,
};
use std::{ops::Range, time::Instant};
use trackcraft_native::mixer::Strip;

enum Unit {
    /// Everything of one track, up to where it has to wait for others.
    Track(usize),
    Groups,
    /// What is left of a track in a group or with a key.
    Rest(usize),
    /// By position in the router.
    Bus(usize),
}

pub(super) struct Plan {
    units: Vec<Unit>,
    tasks: Tasks,
    ways: Option<Ways>,
    /// Tracks that end with their first unit.
    whole: Vec<bool>,
    /// Tracks in the numbered groups, and those ducked by one.
    members: Vec<usize>,
    /// The pieces of the timeline in this block, and how far the performance
    /// is ahead of each.
    spans: Vec<(Range<i64>, u64)>,
    faults: Vec<Option<anyhow::Error>>,
    /// Time that each unit took lately. The longest are started first.
    took: Vec<AtomicU64>,
    blocks: u32,
    /// The units in an order that one thread can take alone.
    order: Vec<usize>,
    /// Nanoseconds that all units took in the last block.
    work: u64,
    /// What units have allocated, on whichever thread they were.
    #[cfg(test)]
    pub allocated: AtomicU64,
}
/// Blocks between two looks at which units take longest.
const SORT: u32 = 64;
/// No unit.
const NONE: usize = usize::MAX;

impl Plan {
    pub fn new(sources: &[Source], router: Option<&routing::Router>) -> Result<Self> {
        let count = sources.len();
        let ways = router.map(|r| r.ways());
        let waits = router.zip(ways.as_ref()).map(|(r, w)| r.needs(w));
        let grouped = |i: &usize| !sources[*i].asleep && (sources[*i].bus || sources[*i].duck);
        let members: Vec<_> = (0..count).filter(grouped).collect();
        let mut units = vec![];
        // The unit that finishes each node of the router. What is deactivated
        // has none, and nobody waits for it.
        let mut last = vec![NONE; count];
        for i in (0..count).filter(|i| !sources[*i].asleep) {
            last[i] = units.len();
            units.push(Unit::Track(i));
        }
        let mut needs = vec![vec![]; units.len()];
        let mut whole = vec![true; count];
        let groups = sources.iter().any(|s| s.bus).then_some(units.len());
        if groups.is_some() {
            units.push(Unit::Groups);
            needs.push(members.iter().map(|&i| last[i]).collect());
        }
        if let Some(waits) = &waits {
            for i in (0..count).filter(|i| !sources[*i].asleep) {
                let held = groups.filter(|_| grouped(&i));
                if held.is_some() || !waits[i].is_empty() {
                    whole[i] = false;
                    let before = std::mem::replace(&mut last[i], units.len());
                    units.push(Unit::Rest(i));
                    needs.push(vec![held.unwrap_or(before)]);
                }
            }
            for i in count..waits.len() {
                if router.is_some_and(|r| r.asleep(i)) {
                    last.push(NONE);
                    continue;
                }
                last.push(units.len());
                units.push(Unit::Bus(i));
                needs.push(vec![]);
            }
            for (i, waits) in waits.iter().enumerate().filter(|w| last[w.0] != NONE) {
                let there = waits.iter().map(|&k| last[k]).filter(|&k| k != NONE);
                needs[last[i]].extend(there);
            }
        }
        ensure!(
            needs.len() <= MOST,
            "This project needs more steps for a block than the engine can take"
        );
        let tasks = Tasks::new(&needs).context("This routing would feed back into itself")?;
        Ok(Self {
            took: units.iter().map(|_| AtomicU64::new(0)).collect(),
            order: tasks.order(),
            // Unknown, so rather too much than too little.
            work: u64::MAX,
            #[cfg(test)]
            allocated: AtomicU64::new(0),
            tasks,
            units,
            ways,
            whole,
            members,
            spans: Vec::with_capacity(BLOCK),
            faults: (0..count).map(|_| None).collect(),
            blocks: 0,
        })
    }
    pub fn ways(&self) -> Option<&Ways> {
        self.ways.as_ref()
    }
    #[cfg(test)]
    pub fn work(&self) -> u64 {
        self.work
    }
    /// Whether anything is worked out for a track.
    #[cfg(test)]
    pub fn holds(&self, track: usize) -> bool {
        let mut units = self.units.iter();
        units.any(|u| matches!(u, Unit::Track(i) | Unit::Rest(i) if *i == track))
    }
    #[cfg(test)]
    pub fn needs(&self) -> Vec<Vec<usize>> {
        self.tasks.before()
    }
    /// Start with what takes longest, so that nobody waits for it in the end.
    fn sort(&mut self) {
        self.blocks += 1;
        if self.blocks.is_multiple_of(SORT) {
            let took = &self.took;
            let time = |i: u16| took[i as usize].load(Relaxed);
            let first = &mut self.tasks.first;
            first.sort_unstable_by_key(|&i| (std::cmp::Reverse(time(i)), i));
            for t in took {
                t.store(t.load(Relaxed) / 2, Relaxed);
            }
        }
    }
}

impl Graph {
    /// Take over the threads and the clocks of the graph before this one.
    pub(super) fn crew_from(&mut self, old: &mut Graph) {
        self.pool = old.pool.take();
        self.costs = old.costs.take();
        self.mixer.time();
    }
    /// As `step`, shared with the pool.
    pub(super) fn spread(&mut self, out: &mut [Frame; BLOCK]) -> Result<usize> {
        let beat = self.joint.as_ref().map_or(Beat::default(), |j| j.beat);
        if beat.begins() || beat.fresh {
            self.open_end();
            self.turn_scenes();
            self.turn_movers();
            patching::feed(&mut self.sources, &self.mixer, self.router.as_ref());
            self.overhear();
            hosted::pass_outs(&mut self.sources);
        }
        let Self {
            pool,
            plan,
            costs,
            router,
            sources,
            mixer,
            groups,
            ahead,
            desk,
            joint,
            ..
        } = self;
        let costs = costs.as_deref();
        // Past the end the sources and buses run on until nothing is under way.
        let room = ahead.room(beat.room());
        let mut beyond = ahead.run_on(&mut self.cursor, room);
        let cursor = beyond.as_mut().map_or(&mut self.cursor, |b| &mut b.0);
        let mut next = cursor.clone();
        let mut frames = 0;
        plan.sort();
        plan.spans.clear();
        while let Some(span) = next.next_span(room - frames) {
            let shift = self.now + frames as u64 - span.start as u64;
            frames += (span.end - span.start) as usize;
            plan.spans.push((span, shift));
        }
        if frames == 0 {
            return Ok(0);
        }
        stretches(
            &mut self.spans,
            &self.sections,
            cursor.clone(),
            self.now,
            frames,
        );
        desk.run(&self.spans, frames);
        let desk = &*desk;
        if let Some((joint, router)) = joint.as_mut().zip(router.as_mut()) {
            joint.take_in(router, &mut plan.ways, self.now, frames);
        }
        let (solo, ease) = (mixer.soloed(), self.ease);
        let strips = mixer.strips().context("This mix cannot be shared")?;
        {
            let stage = router
                .as_mut()
                .zip(plan.ways.as_mut())
                .map(|(r, w)| r.stage(w, desk, &self.spans, frames, costs));
            let stage = stage.as_ref();
            let tracks = Lent::new(sources);
            let strips = Lent::new(strips);
            let faults = Lent::new(&mut plan.faults);
            // The only unit that needs them takes all of them at once.
            let groups = Lent::new(std::slice::from_mut(groups));
            let (units, took, whole) = (&plan.units, &plan.took, &plan.whole);
            let sum = AtomicU64::new(0);
            let members = &plan.members[..];
            let spans = &plan.spans[..];
            #[cfg(test)]
            let allocated = &plan.allocated;
            let work = |unit: usize| {
                let began = Instant::now();
                #[cfg(test)]
                let before = device_tests::allocated();
                // SAFETY: a track, its strip and its node belong to the unit
                // `Track`. What `Rest` and `Groups` reach of them is theirs
                // after that, since they wait for it, and `Rest` waits for
                // `Groups`, too. A bus only reads nodes that it waits for.
                unsafe {
                    match units[unit] {
                        Unit::Track(i) => {
                            let (source, strip) = (&mut *tracks.at(i), &mut *strips.at(i));
                            if let Err(e) = render(source, strip, solo, spans) {
                                *faults.at(i) = Some(e);
                            }
                            if let Some(stage) = stage {
                                for s in source.spouts() {
                                    if let Some(raw) = &mut s.late {
                                        stage.load_spout(i, s.to, raw.take(frames));
                                    }
                                }
                                if let Some(given) = &mut source.given_key {
                                    stage.load_given(i, given.each_mut().map(|g| g.take(frames)));
                                }
                                stage.load(i, strip.stem(frames));
                                if let Some(raw) = &mut source.raw {
                                    stage.load_raw(i, raw.take(frames));
                                }
                            }
                            if let Some(costs) = costs {
                                costs.add(i, began);
                            }
                            if let Some(stage) = stage.filter(|_| whole[i]) {
                                stage.run(i);
                            }
                        }
                        Unit::Groups => {
                            let stem = |i| match stage {
                                Some(stage) => stage.track(i),
                                None => (*strips.at(i)).stem(frames),
                            };
                            add_groups(&tracks, members, (&mut *groups.at(0), ease), frames, stem);
                        }
                        Unit::Rest(i) => {
                            if let Some(stage) = stage {
                                let source = &*tracks.at(i);
                                if source.bus || source.duck {
                                    stage.scale(i, &source.post);
                                }
                                stage.run(i);
                            }
                        }
                        Unit::Bus(i) => {
                            if let Some(stage) = stage {
                                stage.run(i);
                            }
                        }
                    }
                }
                #[cfg(test)]
                allocated.fetch_add(device_tests::allocated() - before, Relaxed);
                let nanos = began.elapsed().as_nanos() as u64;
                took[unit].fetch_add(nanos, Relaxed);
                sum.fetch_add(nanos, Relaxed);
            };
            let heavy = |p: &&mut pool::Pool| u128::from(plan.work) >= p.light.as_nanos();
            match pool.as_mut().filter(heavy) {
                Some(pool) => pool.run(&plan.tasks, &work),
                None => plan.order.iter().for_each(|&unit| work(unit)),
            }
            plan.work = sum.into_inner();
        }
        if let Some(e) = plan.faults.iter_mut().find_map(Option::take) {
            return Err(e);
        }
        mixer.played(frames);
        *cursor = next;
        if joint.is_some() {
            for s in sources.iter_mut().filter(|s| s.scout.is_some()) {
                for (span, shift) in &plan.spans {
                    s.deck.shift = *shift;
                    s.scout_on(span.clone())?;
                }
            }
        }
        performance::finish_block(&mut self.now, frames, sources);
        listen(&mut self.cue, frames, mixer, router.as_mut());
        if let Some((joint, router)) = joint.as_mut().zip(router.as_ref()) {
            let at = self.now - frames as u64;
            joint.finish(router, &plan.ways, at, &mut self.cue[..frames]);
        }
        let out = &mut out[..frames];
        if let Some(router) = router {
            match joint {
                Some(joint) => {
                    router.remember(beat.at, frames);
                    router.pass_late(sources, beat.at, frames);
                    joint.beat.go_on(frames);
                }
                None => {
                    router.pass_keys(sources, frames);
                    router.pass_ears(sources, frames);
                }
            }
            router.trouble()?;
            out.fill([0.; 2]);
            for j in (0..router.len()).filter(|&j| router.direct(j)) {
                add(out, router.stem(j));
            }
        } else if self.routed {
            out.fill([0.; 2]);
            for (j, source) in sources.iter().enumerate() {
                let stem = mixer.stem(j).unwrap_or(&[]).chunks_exact(2);
                for ((dst, src), gain) in out.iter_mut().zip(stem).zip(&source.post) {
                    dst[0] += src[0] * gain;
                    dst[1] += src[1] * gain;
                }
            }
        } else {
            for (dst, src) in out.iter_mut().zip(mixer.sum().chunks_exact(2)) {
                dst.copy_from_slice(src);
            }
        }
        lift(&mut self.lift, self.master, out);
        self.desk.hear(out);
        Ok(beyond.map_or(frames, |b| b.1))
    }
}

/// The fader of the master, which goes to another value in a moment.
pub(super) fn lift(way: &mut Glide<1>, master: f32, out: &mut [Frame]) {
    way.aim([f64::from(master)]);
    if !way.moving() {
        out.as_flattened_mut().iter_mut().for_each(|x| *x *= master);
        return;
    }
    for f in out {
        let gain = way.next()[0] as f32;
        *f = f.map(|x| x * gain);
    }
}

/// Add up what is cued, in step with the finished mix.
pub(super) fn listen(
    out: &mut [Frame; BLOCK],
    frames: usize,
    mixer: &BlockMixer,
    router: Option<&mut routing::Router>,
) {
    out[..frames].fill([0.; 2]);
    match router {
        Some(router) => router.cued(mixer, out, frames),
        None => {
            let taps = (0..mixer.len()).filter_map(|i| mixer.cue(i));
            taps.for_each(|tap| add(out, tap));
        }
    }
}
pub(super) fn add(out: &mut [Frame], stem: &[f32]) {
    for (dst, src) in out.iter_mut().zip(stem.chunks_exact(2)) {
        dst[0] += src[0];
        dst[1] += src[1];
    }
}
/// One track through its strip.
fn render(
    source: &mut Source,
    strip: &mut Strip,
    solo: bool,
    spans: &[(Range<i64>, u64)],
) -> Result<()> {
    let pieces = spans.iter().map(|s| s.0.clone());
    strip.play(solo, pieces, |k, span, dst| {
        source.deck.shift = spans[k].1;
        source.pull(span, dst)
    })
}
/// As `group_gains`, for the tracks that are in a group or follow one. The
/// gains of all others are one from the start.
///
/// # Safety
/// No other unit may reach these tracks at the same time.
unsafe fn add_groups<'a>(
    tracks: &Lent<'_, Source>,
    members: &[usize],
    (groups, ease): (&mut [Group], [f32; 2]),
    frames: usize,
    stem: impl Fn(usize) -> &'a [f32],
) {
    for group in &mut *groups {
        group.sum[..frames].fill([0.; 2]);
    }
    for &i in members {
        let s = &*tracks.at(i);
        if s.bus {
            s.add_to(groups, &stem(i)[..frames * 2]);
        }
    }
    groups.iter_mut().for_each(|g| g.follow(frames, ease));
    for &i in members {
        (*tracks.at(i)).take_gain(groups, frames);
    }
}
