// SPDX-License-Identifier: GPL-3.0-or-later
//! What a bounce does to a project: which parts of which tracks are rendered,
//! and where the new audio goes.
//!
//! `print` renders and changes nothing. `onto_tracks` and `in_place` put what it
//! gives into a project, whose older state is the way back.
use super::{
    folders::Folder,
    launcher::{self, Quantum},
    media::Build,
    stemtypes::Type,
    takes::Place,
    *,
};
pub use crate::audio::bounce::{Point, Printed, Spot};
use crate::audio::{
    automation::{self, Owner, Param},
    bounce::{self, Cut, Print, Share, Tap},
    mastering::Progress,
    modulation::{self, Home},
    routing::{Dynamics, Key, Output, Side},
    sound::Kind,
    trim,
};
use std::borrow::Cow;

#[path = "bounce/alone.rs"]
mod alone;

/// What follows the end of the chosen material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tail {
    None,
    Bars(u32),
    /// Until it is silent, with a limit.
    #[default]
    Silent,
}
pub const MAX_BARS: u32 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Clips of the arrangement, by track and position.
    Clips(Vec<(usize, usize)>),
    /// Slots of the launcher, by track and scene.
    Slots(Vec<(usize, usize)>),
    /// Whole channels, or what they play in a range of the song.
    Spots(Vec<Spot>, Option<(u64, u64)>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub what: What,
    pub point: Point,
    pub tail: Tail,
    /// Sends of a folder or bus with their returns.
    pub returns: bool,
}
/// What becomes of the source when its sound goes to a new track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Source {
    /// So that the song sounds as it did.
    #[default]
    Mute,
    Keep,
}

/// One part of the order that was rendered.
pub struct Take {
    pub spot: Spot,
    pub point: Point,
    pub returns: bool,
    /// Side of the crossfader that it still has ahead of it.
    side: Option<Side>,
    /// The chosen clips, or the slot.
    clips: Vec<usize>,
    slot: Option<usize>,
    range: Option<(u64, u64)>,
    /// Goes back to its track by itself, see `alone`.
    alone: bool,
    pub printed: Printed,
}
/// The same before it is.
enum Job {
    /// Channels that need the same state of the song.
    Song(Box<Session>, Vec<(Tap, Vec<usize>)>),
    Slot(usize, usize, Point, Tail),
}

fn name(s: &Session, spot: Spot) -> String {
    match spot {
        Spot::Track(i) => s.tracks.get(i).map(|t| t.lane.name.clone()),
        Spot::Bus(id) => s.routing.bus(id).map(|b| b.name.clone()),
        Spot::Folder(id) => s.folder(id).map(|f| f.name.clone()),
    }
    .unwrap_or_default()
}
/// What a printed signal has still ahead of it at a point: the parameters whose
/// curves go on to act on it.
fn ahead(point: Point, p: &Param) -> bool {
    match point {
        Point::Raw => p.strip() || p.envelope(),
        // The dynamics of the strip come ahead of its fader.
        Point::Devices => p.strip() && !matches!(p, Param::Sidechain(_)),
        Point::Strip => matches!(p, Param::Send(_)),
    }
}
/// Clips of a track that are heard, as stretches of the song. Audio that lies
/// over other audio is one with it. Notes give way to the clip that starts
/// later, and those that ring on behind their clip are part of it, up to where
/// the next stretch begins, which has the rest of them.
fn stretches(t: &Track, clips: &[usize]) -> Vec<(u64, u64)> {
    let ends = t.clip_ends();
    let mut all: Vec<_> = clips
        .iter()
        .map(|&j| (t.lane.clips[j].start, ends[j], j))
        .filter(|p| p.0 < p.1)
        .collect();
    all.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for &(a, b, _) in &all {
        match out.last_mut() {
            Some(last) if a < last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    for (a, _, j) in all {
        let c = &t.lane.clips[j];
        let Some(k) = out.iter().position(|p| (p.0..p.1).contains(&a)) else {
            continue;
        };
        if c.rings() {
            let next = out.get(k + 1).map_or(MAX_FRAMES, |p| p.0);
            t.each_note(c, ends[j], |x| out[k].1 = out[k].1.max(x.end.min(next)));
        }
    }
    out
}
/// Clips that a bounce of the whole track in place takes at a point. One that
/// has been through the devices is no part of what is ahead of them.
fn heard(t: &Track, point: Point) -> Vec<usize> {
    let clips = t.lane.clips.iter().enumerate();
    let mine = |c: &Clip| c.heard() && !(point == Point::Raw && c.past);
    clips.filter(|c| mine(c.1)).map(|c| c.0).collect()
}

impl Session {
    pub fn spot_name(&self, spot: Spot) -> String {
        name(self, spot)
    }
    /// Where a tail that begins at `at` has to end.
    fn rest(&self, at: u64, tail: Tail) -> u64 {
        let end = match tail {
            Tail::None => at,
            Tail::Bars(n) => {
                // Whole bars from the next line on, as long as they are there.
                let map = self.sections();
                let line = |at| launcher::boundary(&map, at, Quantum::Bar);
                let first = line(at);
                let last = (0..n.min(MAX_BARS)).fold(first, |at, _| line(at));
                // As many beats from here on, wherever the tempo goes.
                let beat = |at: u64| tempo::beat(&map, at as f64);
                tempo::frame(&map, beat(at) + beat(last) - beat(first)).max(at)
            }
            Tail::Silent => at + bounce::CEILING.max(bounce::rings(self)),
        };
        end.min(MAX_FRAMES)
    }
    fn cuts_of(&self, parts: &[(u64, u64)], tail: Tail) -> Vec<Cut> {
        let next = |i: usize| parts.get(i + 1).map_or(MAX_FRAMES, |p| p.0);
        let cut = |(i, &(from, to)): (usize, &(u64, u64))| Cut {
            from,
            to,
            limit: self.rest(to, tail).min(next(i)),
            quiet: tail == Tail::Silent,
            all: None,
        };
        parts.iter().enumerate().map(cut).collect()
    }
    /// Whether a track sounds where it has no clips: from what another track
    /// plays, in any of its chains.
    fn fed(&self, track: usize) -> bool {
        let Some(t) = self.tracks.get(track).map(Track::awake) else {
            return false;
        };
        let receives = |l: &&Lane| {
            let notes = l.sequence.as_ref();
            let notes = notes.is_some_and(|q| !q.fx.posts().is_empty());
            let sound = (0..l.sound.len()).filter_map(|i| l.sound.module(i));
            let mut sound = sound.filter(|m| m.on && m.kind == Kind::Receiver);
            notes && t.sequence().is_ok() || l.sound.enabled && sound.any(|m| m.tap.is_some())
        };
        t.lane.feed.is_some() || t.lane.lanes().iter().any(receives)
    }
    /// Whether a note effect, a receiver or a modulator elsewhere goes by the
    /// notes of a track.
    fn followed(&self, track: usize) -> bool {
        let id = self.tracks[track].lane.routing.id;
        let follows = |(i, o): (usize, &Track)| {
            let o = o.awake();
            let chords = o
                .lane
                .lanes()
                .into_iter()
                .filter_map(|l| l.sequence.as_ref());
            let mut all = chords.flat_map(|q| q.fx.all());
            let chord = id != 0 && all.any(|d| d.plays() && notefx::source(d) == Some(id));
            let there = i != track && !o.lane.rest.track;
            chord || there && self.posts(i).iter().any(|p| p.0 == track)
        };
        let mut all = self.tracks.iter().enumerate();
        all.any(follows) || modulation::overheard(self, id)
    }
    /// Whether anything listens to a track ahead of its fader, or even ahead of
    /// its devices.
    fn tapped(&self, track: usize) -> (bool, bool) {
        let id = self.tracks[track].lane.routing.id;
        let mut out = (false, false);
        let mut all = self.clone();
        all.taps_mut(&mut |tap| {
            if let Some(t) = tap.filter(|t| id != 0 && t.key == Key::Track(id)) {
                out.0 |= t.pre;
                out.1 |= t.first;
            }
        });
        // The sidechains of other tracks and of buses are none of their devices.
        let others = self.tracks.iter().enumerate().filter(|t| t.0 != track);
        let others = others.map(|(_, t)| &t.lane.routing.dynamics);
        let buses = self.routing.buses.iter().map(|b| &b.dynamics);
        let ahead = |d: &Dynamics| d.pre && d.key == Key::Track(id);
        out.0 |= id != 0 && others.chain(buses).any(ahead);
        out
    }
    /// Whether a channel is deactivated as a whole.
    fn rests(&self, spot: Spot) -> bool {
        let bus = |id| self.routing.bus(id).is_some_and(|b| b.off);
        match spot {
            Spot::Track(i) => self.tracks.get(i).is_some_and(|t| t.lane.rest.track),
            Spot::Bus(id) => bus(id),
            Spot::Folder(id) => self.folder(id).is_some_and(|f| bus(f.bus)),
        }
    }
    /// Why a channel cannot be bounced, if so.
    fn bounceable(&self, spot: Spot) -> Result<()> {
        ensure!(
            !self.rests(spot),
            "{what} is deactivated. Reactivate it before bouncing it",
            what = name(self, spot)
        );
        if let Spot::Track(i) = spot {
            let t = self.tracks.get(i).context("Choose a track")?;
            // Clips of audio beside notes that nobody hears go on as they are.
            let notes = |c: &Clip| c.heard() && t.keys(c);
            self.playable(i, t.tape.is_none() || t.lane.all_clips().any(notes))?;
        } else {
            let there = match spot {
                Spot::Bus(id) => self.routing.bus(id).is_some(),
                Spot::Folder(id) => self.folder(id).is_some() && !self.folder_tracks(id).is_empty(),
                Spot::Track(_) => true,
            };
            ensure!(there, "Choose a folder with tracks in it");
        }
        Ok(())
    }
    /// Whether the program can hear what a track plays, `notes` if it is about
    /// clips of those.
    fn playable(&self, i: usize, notes: bool) -> Result<()> {
        ensure!(
            !self.rests(Spot::Track(i)),
            "{name} is deactivated. Reactivate it before bouncing it",
            name = self.tracks[i].lane.name
        );
        let t = &self.tracks[i];
        if !notes || t.sequence().is_err() {
            return Ok(());
        }
        let lane = &t.awake().lane;
        ensure!(
            !t.lane.mute_keys() || lane.modular.active(),
            "Nothing plays the notes of {name} yet. Choose an instrument first",
            name = t.lane.name
        );
        ensure!(
            !lane.hollow() || lane.modular.active(),
            "The instrument of {name} is deactivated. Reactivate it before bouncing it",
            name = t.lane.name
        );
        ensure!(
            t.lane.midi.output.is_none(),
            "An instrument outside of the computer plays {name}. Record its sound instead",
            name = t.lane.name
        );
        Ok(())
    }
    /// Whether anything between the clips of a track and this point is at work,
    /// so that printing one clip changes what the others go through.
    fn works(&self, track: usize, point: Point) -> bool {
        let t = self.tracks[track].awake();
        let l = &t.lane;
        let drawn = |p: &Param| p.envelope() || matches!(p, Param::Tremolo | Param::AutoPan);
        let devices = || {
            l.fx != Fx::Dry
                || l.chain.iter().any(|d| d.enabled && d.fx != Fx::Dry)
                || l.sound.enabled && !l.sound.modules.is_empty()
                || l.modular.active()
                || l.plugin.is_some() && !l.bypass
                || !l.automation.is_empty()
                || !l.pan_curve.is_empty()
                || l.depth != 0.
                || l.pan_depth != 0.
                || l.curves.iter().any(|c| drawn(c.param.base()))
                || launcher::sweeps::curves(&l.sweeps).any(|c| drawn(c.param.base()))
                || !l.modulation.list.is_empty()
                || l.routing.dynamics.key != Key::None
        };
        // Chains beside the clips are heard ahead of the devices.
        let beside = l.rig.as_ref().is_some_and(|r| r.on);
        t.sequence().is_ok()
            || beside
            || point == Point::Strip
            || point == Point::Devices && devices()
    }
    fn jobs(&self, order: &Order, inside: bool) -> Result<Vec<Job>> {
        let Order { point, tail, .. } = *order;
        if inside && order.alone() {
            let out = self.alone_jobs(order)?;
            self.wired(&out)?;
            return Ok(out);
        }
        let mut out: Vec<Job> = vec![];
        match &order.what {
            What::Clips(clips) => {
                let mut clips = clips.clone();
                clips.sort_unstable();
                clips.dedup();
                ensure!(!clips.is_empty(), "Select a clip");
                let heard = |&(i, j): &(usize, usize)| {
                    let c = self.tracks.get(i).and_then(|t| t.lane.clips.get(j));
                    c.is_some_and(Clip::heard)
                };
                ensure!(
                    clips.iter().all(heard),
                    "Select clips that are not silenced"
                );
                for own in clips.chunk_by(|a, b| a.0 == b.0) {
                    let i = own[0].0;
                    self.bounceable(Spot::Track(i))?;
                    let own: Vec<usize> = own.iter().map(|c| c.1).collect();
                    let mut s = self.clone();
                    s.tracks[i].cut_covered((0, MAX_FRAMES));
                    let lane = &mut s.tracks[i].lane;
                    // Slots that go along with the arrangement stay as they are.
                    for (j, c) in lane.clips.iter_mut().enumerate() {
                        c.silent |= !own.contains(&j);
                    }
                    let parts = stretches(&s.tracks[i], &own);
                    let tap = Tap {
                        spot: Spot::Track(i),
                        point,
                        returns: false,
                        alone: false,
                        cuts: self.cuts_of(&parts, tail),
                    };
                    out.push(Job::Song(s.into(), vec![(tap, own)]));
                }
            }
            What::Slots(slots) => {
                let mut slots = slots.clone();
                slots.sort_unstable();
                slots.dedup();
                ensure!(!slots.is_empty(), "Select a filled slot");
                for (i, j) in slots {
                    self.bounceable(Spot::Track(i))?;
                    let c = self.tracks[i].lane.slot(j);
                    let c = c.context("Select a filled slot")?;
                    ensure!(c.heard(), "Select clips that are not silenced");
                    out.push(Job::Slot(i, j, point, tail));
                }
            }
            What::Spots(spots, range) => {
                ensure!(!spots.is_empty(), "Select a track");
                let end = self.end();
                let (from, to) = range.unwrap_or((0, end));
                let to = to.min(MAX_FRAMES);
                ensure!(from < to, "Select a range with clips in it");
                let mut plain = vec![];
                for &spot in spots {
                    if spots.len() > 1 && self.rests(spot) {
                        continue;
                    }
                    self.bounceable(spot)?;
                    let sound = matches!(spot, Spot::Track(_));
                    ensure!(
                        point != Point::Raw || sound,
                        "Take a folder or bus before or after its fader"
                    );
                    let tracks: Vec<usize> = match spot {
                        Spot::Track(i) => vec![i],
                        Spot::Folder(id) => {
                            let all = self.folder_tracks(id);
                            all.filter(|i| self.in_folder(*i, id)).collect()
                        }
                        // Anything may be sent there.
                        Spot::Bus(_) => (0..self.tracks.len()).collect(),
                    };
                    let within = |i: &usize| {
                        let l = &self.tracks[*i].lane;
                        let heard = |c: &Clip| c.heard() && c.start < to && c.end() > from;
                        !l.rest.track && (self.fed(*i) || l.clips.iter().any(heard))
                    };
                    if !tracks.iter().any(within) {
                        ensure!(spots.len() > 1, "Nothing plays here to bounce");
                        continue;
                    }
                    let tap = Tap {
                        spot,
                        point,
                        returns: order.returns && !sound && point == Point::Strip,
                        alone: false,
                        cuts: self.cuts_of(&[(from, to)], tail),
                    };
                    // With a tail, nothing new may begin behind the range.
                    let ends = to < end && tail != Tail::None;
                    let as_is = !tap.returns
                        && !ends
                        && match spot {
                            Spot::Track(i) => bounce::sounds(self, i),
                            Spot::Bus(id) => self.routing.bus(id).is_some_and(|b| !b.mute),
                            Spot::Folder(_) => true,
                        };
                    if as_is {
                        plain.push((tap, vec![]));
                        continue;
                    }
                    let mut s = self.clone();
                    if ends {
                        for i in tracks {
                            let clips = &mut s.tracks[i].lane.clips;
                            let cut = clips.iter().filter_map(|c| c.slice(0, to));
                            *clips = cut.collect();
                            s.tracks[i].lane.settle_clips();
                        }
                    }
                    out.push(Job::Song(s.into(), vec![(tap, vec![])]));
                }
                if !plain.is_empty() {
                    out.push(Job::Song(self.clone().into(), plain));
                }
                ensure!(!out.is_empty(), "Nothing plays here to bounce");
            }
        }
        if inside {
            out = self.widen(order, out)?;
        }
        self.wired(&out)?;
        Ok(out)
    }
    /// Names of the channels whose hardware these jobs need. It has to play the
    /// song in real time first, and an error tells why that would not help.
    fn wired(&self, jobs: &[Job]) -> Result<Vec<String>> {
        let mut all: Vec<String> = vec![];
        if crate::audio::io::bay::needs(self).is_empty() {
            return Ok(all);
        }
        for job in jobs {
            match job {
                Job::Song(s, taps) => {
                    let taps: Vec<Tap> = taps.iter().map(|t| t.0.clone()).collect();
                    all.extend(bounce::hardware(self, s, &taps)?);
                }
                Job::Slot(i, _, point, _) => {
                    let tap = Tap {
                        spot: Spot::Track(*i),
                        point: *point,
                        returns: false,
                        alone: false,
                        cuts: vec![],
                    };
                    let names = bounce::hardware(self, self, &[tap])?;
                    ensure!(names.is_empty(), bounce::NO_SLOTS);
                }
            }
        }
        all.sort_unstable();
        all.dedup();
        Ok(all)
    }
    /// Tracks and buses whose hardware has to be heard in real time before this
    /// can be bounced.
    pub fn bounce_needs(&self, order: &Order, inside: bool) -> Result<Vec<String>> {
        self.wired(&self.jobs(order, inside)?)
    }
    /// For a bounce that stays on its track: once the devices are off, or the
    /// notes are gone, everything else on the track has to be printed too.
    fn widen(&self, order: &Order, jobs: Vec<Job>) -> Result<Vec<Job>> {
        let Order { point, tail, .. } = *order;
        let mut out = vec![];
        let mut done = vec![];
        for job in jobs {
            let parts = match job {
                Job::Slot(i, ..) => vec![i],
                Job::Song(_, ref taps) => {
                    let track = |t: &(Tap, Vec<usize>)| match t.0.spot {
                        Spot::Track(i) => Ok(i),
                        _ => bail!("Bounce a folder or bus to a new track"),
                    };
                    taps.iter().map(track).collect::<Result<_>>()?
                }
            };
            let mut kept = vec![];
            for &i in &parts {
                self.replaceable(i, point)?;
                if !self.works(i, point) {
                    kept.push(i);
                } else if !done.contains(&i) {
                    done.push(i);
                    let lane = &self.tracks[i].lane;
                    let mut all = stretches(&self.tracks[i], &heard(&self.tracks[i], point));
                    if self.fed(i) {
                        // It may sound anywhere.
                        all = vec![(0, self.end())];
                    }
                    if let What::Spots(_, Some((from, to))) = order.what {
                        // The range becomes one clip, and the rest stays apart.
                        let cut = |&(a, b): &(u64, u64)| [(a, b.min(from)), (a.max(to), b)];
                        all = all.iter().flat_map(cut).filter(|p| p.0 < p.1).collect();
                        all.push((from, to));
                        all.sort_unstable();
                    }
                    if !all.is_empty() {
                        let mut cuts = self.cuts_of(&all, tail);
                        if tail == Tail::Silent {
                            // Some devices are heard before what they are fed,
                            // and others without anything. A patch may even
                            // begin again after a long silence.
                            let t = self.tracks[i].awake();
                            let alone = t.lane.modular.active() || t.lane.plugin.is_some();
                            let end = if alone { self.end() } else { 0 };
                            cuts.iter_mut().for_each(|c| c.all = Some(0));
                            if let Some(last) = cuts.last_mut() {
                                last.all = Some(end);
                                last.limit = last.limit.max(end).min(MAX_FRAMES);
                            }
                        }
                        let tap = Tap {
                            spot: Spot::Track(i),
                            point,
                            returns: false,
                            alone: false,
                            cuts,
                        };
                        out.push(Job::Song(self.clone().into(), vec![(tap, vec![])]));
                    }
                    for (j, c) in lane.slots.iter().flatten().enumerate() {
                        let skips = |c: &Clip| point == Point::Raw && c.past;
                        if c.as_ref().is_some_and(|c| c.heard() && !skips(c)) {
                            out.push(Job::Slot(i, j, point, tail));
                        }
                    }
                }
            }
            match job {
                Job::Song(s, mut taps) => {
                    taps.retain(|t| matches!(t.0.spot, Spot::Track(i) if kept.contains(&i)));
                    if let What::Spots(_, None) = order.what {
                        // Clip by clip, not one long one.
                        for (tap, _) in &mut taps {
                            let Spot::Track(i) = tap.spot else { continue };
                            let t = &self.tracks[i];
                            let parts = stretches(t, &heard(t, point));
                            tap.cuts = self.cuts_of(&parts, tail);
                        }
                    }
                    if !taps.is_empty() {
                        out.push(Job::Song(s, taps));
                    }
                }
                Job::Slot(i, ..) if kept.contains(&i) => out.push(job),
                Job::Slot(..) => {}
            }
        }
        if point == Point::Raw {
            // They stay where they are.
            for job in &mut out {
                let Job::Song(s, _) = job else { continue };
                let all = s.tracks.iter_mut().flat_map(|t| &mut t.lane.clips);
                all.filter(|c| c.past).for_each(|c| c.silent = true);
            }
        }
        Ok(out)
    }
    /// Refuse to print a track if what still moves its fader or sends needs what
    /// is gone from it then: its notes, or its modular patch.
    fn moves_on(&self, track: usize, point: Point) -> Result<()> {
        let t = self.tracks[track].awake();
        let (l, notes) = (&t.lane, t.sequence().is_ok());
        // The sidechain turns down the room as well, which stays behind.
        let room = |p: &Param| matches!(p, Param::Room);
        let room = l.send != 0.
            || l.curves.iter().any(|c| room(c.param.base()))
            || launcher::sweeps::curves(&l.sweeps).any(|c| room(c.param.base()))
            || l.carried().into_iter().any(room)
            || !bounce::needed(&l.modulation, room).list.is_empty();
        ensure!(
            point != Point::Devices || l.routing.dynamics.key == Key::None || !room,
            "The room of {name} comes ahead of its sidechain. Bounce it after the fader instead",
            name = l.name
        );
        let patch = l.modular.active() && (notes || point != Point::Raw);
        let stays = |p: &Param| match point {
            Point::Raw => !bounce::printed_with(p, notes),
            _ => ahead(point, p),
        };
        let left = bounce::needed(&l.modulation, stays);
        // Curves that notes and events carry are gone with them, too.
        let moves = |p: &Param| match p {
            Param::Modulator { modulator, .. } | Param::Route { modulator, .. } => {
                left.list.iter().any(|m| m.id == *modulator)
            }
            p => stays(p),
        };
        let info = |p: &Param| automation::info(self, automation::Owner::Track(track), p);
        if let Some(info) = l.carried().into_iter().filter(|p| moves(p)).find_map(info) {
            bail!(
                "Event curves of {name} move {info}. {what}",
                name = l.name,
                info = info.label(),
                what = match point {
                    Point::Raw => "Bounce it before the fader instead",
                    Point::Devices => "Bounce it after the fader instead",
                    Point::Strip => "That comes after this point, so it cannot be bounced alone",
                }
            );
        }
        let lost = left.list.iter().any(|m| {
            let taken = m.kind == modulation::Kind::Offered && patch;
            m.on && (taken || notes && m.hears_notes())
        });
        ensure!(
            !lost,
            "Modulators of {name} need its notes or its patch. {what}",
            name = l.name,
            what = match point {
                Point::Raw => "Bounce it before the fader instead",
                Point::Devices => "Bounce it after the fader instead",
                Point::Strip => "They move its sends, so it cannot be bounced alone",
            }
        );
        Ok(())
    }
    /// Refuse to print a track if layers of its instrument send for themselves:
    /// the printed sound has no layers any more.
    fn layers_on(&self, track: usize) -> Result<()> {
        let l = &self.tracks[track].lane;
        let sends = l.layers().iter().any(|l| !l.routing.sends.is_empty());
        ensure!(
            !sends,
            "Layers of {name} have sends of their own, so it cannot be bounced alone",
            name = l.name
        );
        Ok(())
    }
    /// Refuse to print the fader of a channel into its sound if a send leaves
    /// ahead of it: that would then get what is behind.
    fn sends_on(&self, spot: Spot, point: Point) -> Result<()> {
        let bus = |id| self.routing.bus(id);
        let mut carried = vec![];
        let (sends, neutral, curves, modulation) = match spot {
            Spot::Track(i) => {
                let l = &self.tracks[i].lane;
                let neutral = l.volume == 1. && l.pan == 0. && l.group == 0;
                carried = l.carried();
                (&l.routing.sends, neutral, (&l.curves, &l.sweeps), &l.modulation)
            }
            _ => {
                let own = match spot {
                    Spot::Folder(id) => self.folder(id).and_then(|f| bus(f.bus)),
                    Spot::Bus(id) => bus(id),
                    Spot::Track(_) => None,
                };
                let Some(b) = own else { return Ok(()) };
                let neutral = b.gain == 1. && b.pan == 0.;
                (&b.sends, neutral, (&b.curves, &b.sweeps), &b.modulation)
            }
        };
        let fader = |p: &Param| matches!(p, Param::Volume | Param::Balance | Param::Mute);
        let swept = launcher::sweeps::curves(curves.1);
        let moves = curves.0.iter().chain(swept).any(|c| fader(c.param.base()))
            || carried.into_iter().any(fader)
            || !bounce::needed(modulation, fader).list.is_empty();
        ensure!(
            point != Point::Strip || !sends.iter().any(|s| s.pre) || neutral && !moves,
            "A send of {what} leaves ahead of its fader. Bounce it before the fader instead",
            what = name(self, spot)
        );
        Ok(())
    }
    /// The output that all of a folder leaves on, if that is one of the device.
    /// One new track cannot play on several, also not if the folder has a bus
    /// and some of its tracks go past it.
    fn leaves(&self, spot: Spot) -> Result<Option<Output>> {
        let Spot::Folder(id) = spot else {
            return Ok(None);
        };
        let all = bounce::folder_outputs(self, id);
        let port = |o: &Output| matches!(o, Output::Port(_));
        if !all.iter().any(port) {
            return Ok(None);
        }
        ensure!(
            all.iter().all(|o| *o == all[0]),
            "The tracks of {what} play on several outputs. Bounce them one by one",
            what = name(self, spot)
        );
        Ok(all.first().copied())
    }
    /// The same for everything of an order that goes to new tracks.
    pub fn moves_along(&self, order: &Order) -> Result<()> {
        // Without its devices it sounds different anyway.
        if order.point == Point::Raw {
            return Ok(());
        }
        let tracks: Vec<usize> = match &order.what {
            What::Clips(all) | What::Slots(all) => all.iter().map(|c| c.0).collect(),
            What::Spots(all, _) => {
                let track = |s: &Spot| match s {
                    Spot::Track(i) => Some(*i),
                    _ => None,
                };
                all.iter().filter_map(track).collect()
            }
        };
        if let What::Spots(all, _) = &order.what {
            all.iter().try_for_each(|s| self.leaves(*s).map(drop))?;
        }
        if let (What::Spots(all, _), false) = (&order.what, order.returns) {
            let mixed = all.iter().filter(|s| !matches!(s, Spot::Track(_)));
            mixed
                .filter(|s| !self.rests(**s))
                .try_for_each(|s| self.sends_on(*s, order.point))?;
        }
        let there = tracks.into_iter().filter(|i| *i < self.tracks.len());
        there
            .filter(|i| !self.rests(Spot::Track(*i)))
            .try_for_each(|i| {
                self.layers_on(i)?;
                self.sends_on(Spot::Track(i), order.point)?;
                self.moves_on(i, order.point)
            })
    }
    /// Refuse to print a track where it is if it would sound different after.
    fn replaceable(&self, track: usize, point: Point) -> Result<()> {
        let t = self.tracks[track].awake();
        let l = &t.lane;
        ensure!(
            l.feed.is_none(),
            "{name} carries another track's output. Bounce it to a new track",
            name = l.name
        );
        ensure!(
            self.outs_of(track) == 0,
            "The instrument of {name} plays on other tracks too. Bounce it to a new track",
            name = l.name
        );
        ensure!(
            point != Point::Raw || t.sequence().is_err() || !l.sound.follows(),
            "Devices of {name} follow its notes. Bounce it before the fader instead",
            name = l.name
        );
        self.layers_on(track)?;
        self.sends_on(Spot::Track(track), point)?;
        self.moves_on(track, point)?;
        let others = self.followed(track);
        ensure!(
            t.sequence().is_err() || !others,
            "Other tracks follow the notes of {name}. Bounce it to a new track",
            name = l.name
        );
        let (pre, first) = self.tapped(track);
        ensure!(
            point == Point::Raw || !first,
            "Other tracks listen to {name} ahead of its devices. Bounce it to a new track",
            name = l.name
        );
        ensure!(
            point != Point::Strip || !pre,
            "Other tracks listen to {name} ahead of its fader. Bounce it before the fader instead",
            name = l.name
        );
        ensure!(
            point != Point::Strip || !l.bus && !l.duck,
            "{name} belongs to a ducking group. Bounce it before the fader instead",
            name = l.name
        );
        Ok(())
    }
    /// Frames that an order renders, for a rough idea before it starts.
    pub fn bounce_length(&self, order: &Order, inside: bool) -> Result<u64> {
        let jobs = self.jobs(order, inside)?;
        Ok(jobs.iter().map(|j| self.weight(j)).sum())
    }
    fn weight(&self, job: &Job) -> u64 {
        match job {
            Job::Song(_, taps) => {
                let ends = taps.iter().filter_map(|t| t.0.cuts.last());
                let last = ends.map(|c| match c.quiet {
                    true => c.to.max(c.all.unwrap_or(0)),
                    false => c.limit,
                });
                last.max().unwrap_or(0)
            }
            Job::Slot(i, j, ..) => self.tracks[*i].lane.slot(*j).map_or(0, |c| c.len * 3),
        }
    }
    /// The project without the trim that printed sound is going to have again,
    /// which would turn it down twice. Only what is printed goes without it: a
    /// device or a patch may listen to others of the same type, and hears them
    /// as before. Other trims are printed.
    fn untrimmed(&self, spots: &[Spot]) -> Cow<'_, Self> {
        let Some(of) = spots.iter().find_map(|s| self.trim_ahead(*s)) else {
            return Cow::Borrowed(self);
        };
        let printed = self.printed(spots);
        let parts = trim::Parts::new(self);
        let all = parts.of.iter().enumerate();
        let kept = all.filter_map(|(i, n)| {
            let t = &parts.types[(*n)?];
            (*t != of || !printed[i]).then(|| (self.owner(i), t.clone()))
        });
        let kept = kept.collect();
        let mut s = self.clone();
        s.routing.master.trims.lend(kept);
        Cow::Owned(s)
    }
    /// Tracks come first and then buses.
    fn owner(&self, i: usize) -> Owner {
        match i.checked_sub(self.tracks.len()) {
            None => Owner::Track(i),
            Some(k) => Owner::Bus(self.routing.buses[k].id),
        }
    }
    /// The strips whose sound is in what is printed of these: a track itself,
    /// and of a folder or a bus all that gets into it behind a fader and all
    /// that it plays and sends into, for its returns.
    fn printed(&self, spots: &[Spot]) -> Vec<bool> {
        let tracks = self.tracks.len();
        let count = tracks + self.routing.buses.len();
        // Where each strip goes, and whether that is behind its fader.
        let ways = |i: usize| -> Vec<(usize, bool)> {
            let (output, sends) = match i.checked_sub(tracks) {
                None => {
                    let r = &self.tracks[i].lane.routing;
                    (r.output, &r.sends)
                }
                Some(k) => {
                    let b = &self.routing.buses[k];
                    (b.output, &b.sends)
                }
            };
            let output = match output {
                Output::Bus(id) => Some((id, true)),
                _ => None,
            };
            let layers = self.tracks.get(i).map_or(vec![], |t| t.lane.layers());
            let layers = layers.iter().flat_map(|l| &l.routing.sends);
            let sends = sends.iter().chain(layers).map(|s| (s.bus, !s.pre));
            let all = output.into_iter().chain(sends);
            all.filter_map(|(id, behind)| Some((tracks + self.routing.index(id)?, behind)))
                .collect()
        };
        let ways: Vec<_> = (0..count).map(ways).collect();
        let mut into = vec![vec![]; count];
        for (i, all) in ways.iter().enumerate() {
            for (k, _) in all.iter().filter(|w| w.1) {
                into[*k].push(i);
            }
        }
        let mut out = vec![false; count];
        for &spot in spots {
            let mut own = vec![false; count];
            let bus = match spot {
                Spot::Track(i) => {
                    out[i] = true;
                    continue;
                }
                Spot::Bus(id) => id,
                Spot::Folder(id) => {
                    self.folder_tracks(id).for_each(|i| own[i] = true);
                    self.folder(id).map_or(0, |f| f.bus)
                }
            };
            if let Some(k) = self.routing.index(bus) {
                own[tracks + k] = true;
            }
            let all = |own: &[bool]| (0..count).filter(|i| own[*i]).collect::<Vec<_>>();
            let mut next = all(&own);
            while let Some(k) = next.pop() {
                let new = into[k].iter().filter(|i| !std::mem::replace(&mut own[**i], true));
                next.extend(new);
            }
            let mut next = all(&own);
            while let Some(i) = next.pop() {
                let on = ways[i].iter().map(|w| w.0);
                next.extend(on.filter(|k| !std::mem::replace(&mut own[*k], true)));
            }
            out.iter_mut().zip(own).for_each(|(o, x)| *o |= x);
        }
        out
    }
    /// Whether a device, a patch or a sidechain listens behind the fader of
    /// something that is in what is printed of this.
    fn listened(&self, spot: Spot) -> bool {
        let printed = self.printed(&[spot]);
        let mut keys = vec![];
        self.clone().taps_mut(&mut |tap| {
            keys.extend(tap.filter(|t| !t.pre && !t.first).map(|t| t.key));
        });
        // Followers and patches that go by the number of a track alone.
        let loose = crate::audio::before::all(self).into_iter();
        keys.extend(loose.filter_map(|(t, _)| t.plain()).map(Key::Track));
        let tracks = self.tracks.iter().map(|t| &t.lane.routing.dynamics);
        let buses = self.routing.buses.iter().map(|b| &b.dynamics);
        keys.extend(tracks.chain(buses).filter(|d| !d.pre).map(|d| d.key));
        keys.into_iter().any(|key| {
            let at = match key {
                Key::None | Key::Track(0) | Key::Input(_) | Key::Own => None,
                Key::Track(id) => {
                    let mut all = self.tracks.iter();
                    all.position(|t| t.lane.routing.id == id)
                }
                Key::Bus(id) => self.routing.index(id).map(|k| self.tracks.len() + k),
            };
            at.is_some_and(|i| printed[i])
        })
    }
    fn trim_ahead(&self, spot: Spot) -> Option<Type> {
        let all = self.types();
        let of = match spot {
            Spot::Track(i) => all.tracks.get(i)?,
            Spot::Bus(id) => all.buses.get(self.routing.index(id)?)?,
            Spot::Folder(id) => {
                let k = self.folders.iter().position(|f| f.id == id)?;
                all.folders.get(k)?
            }
        };
        of.clone().filter(|t| trim::moves(self, t))
    }
    /// Channels that leave out another trim are printed on their own, and so is
    /// one that others listen to: they are to hear it with its trim.
    fn by_trim(&self, jobs: Vec<Job>) -> Vec<Job> {
        let mut out = vec![];
        for job in jobs {
            let Job::Song(s, parts) = job else {
                out.push(job);
                continue;
            };
            let mut groups: Vec<(Option<Type>, bool, Vec<_>)> = vec![];
            for part in parts {
                let spot = part.0.spot;
                let of = self.trim_ahead(spot);
                let alone = of.is_some() && self.listened(spot);
                let own = |all: &[(Tap, _)]| all.iter().all(|p| p.0.spot == spot);
                match groups
                    .iter_mut()
                    .find(|g| g.0 == of && (own(&g.2) || !g.1 && !alone))
                {
                    Some(g) => g.2.push(part),
                    None => groups.push((of, alone, vec![part])),
                }
            }
            for (_, _, parts) in groups {
                let spots: Vec<Spot> = parts.iter().map(|p| p.0.spot).collect();
                let new = match s.untrimmed(&spots) {
                    Cow::Owned(new) => new.into(),
                    Cow::Borrowed(_) => s.clone(),
                };
                out.push(Job::Song(new, parts));
            }
        }
        out
    }
    /// Render everything an order asks for, off the audio thread and without a
    /// change to the project. `inside` prepares it for `in_place`. Its audio is
    /// in scratch files in `dir` that go away with it.
    pub fn print(
        &self,
        order: &Order,
        inside: bool,
        dir: &Path,
        progress: &Progress,
    ) -> Result<Vec<Take>> {
        let jobs = self.by_trim(self.jobs(order, inside)?);
        let total = jobs.iter().map(|j| self.weight(j)).sum();
        let mut done = 0;
        let range = match order.what {
            What::Spots(_, range) => range,
            _ => None,
        };
        let mut out = vec![];
        for job in jobs {
            let share = Share { done, total };
            done += self.weight(&job);
            match job {
                Job::Song(s, parts) => {
                    let (taps, clips): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
                    let all = bounce::take(&s, &taps, dir, share, progress)?;
                    for ((tap, clips), printed) in taps.into_iter().zip(clips).zip(all) {
                        out.push(Take {
                            side: bounce::side(&s, &tap),
                            spot: tap.spot,
                            point: tap.point,
                            returns: tap.returns,
                            clips,
                            slot: None,
                            range,
                            alone: tap.alone,
                            printed,
                        });
                    }
                }
                Job::Slot(track, slot, point, tail) => {
                    let at = self.section(0).frame;
                    let tail = match tail {
                        Tail::None => None,
                        tail => Some(self.rest(at, tail) - at),
                    };
                    let seat = (track, slot);
                    let own = self.untrimmed(&[Spot::Track(track)]);
                    let alone = inside && order.alone();
                    let at = (point, alone);
                    let printed = bounce::take_slot(&own, seat, at, tail, dir, share, progress)?;
                    out.push(Take {
                        side: self.tracks[track].lane.routing.side,
                        spot: Spot::Track(track),
                        point,
                        returns: false,
                        clips: vec![],
                        slot: Some(slot),
                        range: None,
                        alone,
                        printed,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Put rendered audio on new tracks below their sources. Returns where
    /// those are now.
    pub fn onto_tracks(&mut self, takes: &[Take], source: Source) -> Result<Vec<usize>> {
        let mut spots: Vec<Spot> = vec![];
        for t in takes {
            if !spots.contains(&t.spot) {
                spots.push(t.spot);
            }
        }
        ensure!(
            self.tracks.len() + spots.len() <= MAX_TRACKS,
            "Track limit reached"
        );
        // From the last one on, so that the places of others stay the same.
        let place = |s: &Self, spot| match spot {
            Spot::Track(i) => i + 1,
            Spot::Folder(id) => s.folder_tracks(id).end,
            Spot::Bus(_) => s.tracks.len(),
        };
        let mut places: Vec<_> = spots.iter().map(|&s| (place(self, s), s)).collect();
        places.sort_by_key(|p| p.0);
        let mut made = vec![];
        for &(at, spot) in places.iter().rev() {
            let own: Vec<&Take> = takes.iter().filter(|t| t.spot == spot).collect();
            let track = self.printed_track(spot, &own, source)?;
            if source == Source::Mute {
                self.hush(spot, &own)?;
            }
            self.tracks.insert(at, track);
            made.iter_mut().for_each(|i| *i += 1);
            made.push(at);
        }
        made.reverse();
        self.settle_folders();
        self.check_whole()?;
        Ok(made)
    }
    fn printed_track(&self, spot: Spot, own: &[&Take], source: Source) -> Result<Track> {
        let first = own.first().context("Nothing was bounced")?;
        let mut t = import_rest()?;
        t.lane.name = told!("{what} (audio)", what = name(self, spot));
        let mut build = Build::new(&t.media, 0);
        let mut clips = vec![];
        let mut slots = vec![];
        for take in own {
            for print in &take.printed.prints {
                let offset = build.frames();
                attach(&mut build, &take.printed, print)?;
                let mut c = Clip {
                    start: print.from,
                    offset,
                    len: print.len(),
                    ..Clip::default()
                };
                if let Spot::Track(i) = spot {
                    c.curves = match take.slot {
                        None => automation::gathered(self, i, (c.start, c.end()), offset),
                        Some(slot) => {
                            let old = self.tracks[i].lane.launched(slot);
                            let old = &*old.context("This slot is empty")?;
                            c.start = old.start;
                            launch_like(&mut c, old);
                            let place = |at: u64| offset + (at - old.offset).min(c.len - 1);
                            automation::remap(old, place)
                        }
                    };
                    c.curves.retain(|x| ahead(take.point, &x.param));
                }
                match take.slot {
                    None => clips.push(c),
                    Some(slot) => slots.push((slot, c)),
                }
            }
        }
        t.media = Arc::new(build.finish()?);
        if !clips.is_empty() {
            t.lane.clips = clips;
        }
        if !slots.is_empty() {
            let mut bank = vec![None; self.scene_count()];
            for (slot, c) in slots {
                *bank.get_mut(slot).context("Choose a slot")? = Some(c);
            }
            t.lane.slots = Some(bank);
        }
        self.dress(&mut t.lane, first, source);
        // Cues are for what one listens to now.
        t.lane.routing.cue = false;
        Ok(t)
    }
    /// Put a recording of the master on a new track at the end, silent so that
    /// it is not heard on top of what it is of. Markers show where frames are
    /// missing.
    pub fn add_recording(
        &mut self,
        name: &str,
        tape: &takes::Tape,
        (start, frames): (u64, u64),
        holes: &[(u64, u64)],
    ) -> Result<usize> {
        ensure!(self.tracks.len() < MAX_TRACKS, "Track limit reached");
        ensure!(
            frames <= MAX_MEDIA,
            "A track holds up to 24 hours of audio. The file has all of it"
        );
        let mut t = import_rest()?;
        let mut build = Build::new(&t.media, 0);
        let offset = build.frames();
        build.attach(tape, 0, frames)?;
        t.media = Arc::new(build.finish()?);
        t.lane.name = name.into();
        t.lane.mute = true;
        // A long one may only fit from the start on.
        let start = if start + frames <= MAX_FRAMES {
            start
        } else {
            0
        };
        t.lane.clips = vec![Clip {
            start,
            offset,
            len: frames,
            ..Clip::default()
        }];
        self.tracks.push(t);
        for (at, _) in holes {
            if self.add_flag(start + at, "Gap in the recording").is_err() {
                break;
            }
        }
        self.check_whole()?;
        Ok(self.tracks.len() - 1)
    }
    /// Give a new track what the signal still has to go through.
    fn dress(&self, new: &mut Lane, take: &Take, source: Source) {
        let behind = |p: &Param| ahead(take.point, p);
        let after = take.point == Point::Strip;
        match take.spot {
            Spot::Track(i) => {
                let l = &self.tracks[i].lane;
                (new.folder, new.look) = (l.folder, l.look);
                new.stem.clone_from(&l.stem);
                new.routing = l.routing.clone();
                new.curves = l
                    .curves
                    .iter()
                    .filter(|c| behind(&c.param))
                    .cloned()
                    .collect();
                if after {
                    (new.volume, new.pan) = (1., 0.);
                } else {
                    (new.volume, new.pan, new.send) = (l.volume, l.pan, l.send);
                    (new.group, new.bus, new.duck) = (l.group, l.bus, l.duck);
                    new.sweeps = launcher::sweeps::only(&l.sweeps, behind);
                    let own = bounce::carried(&l.modulation, &l.curves);
                    new.modulation = own.0;
                    new.curves.extend(own.1);
                }
                if take.point == Point::Raw {
                    new.automation = l.automation.clone();
                    new.pan_curve = l.pan_curve.clone();
                    new.stepped = l.stepped;
                } else {
                    new.routing.dynamics = Default::default();
                }
                // Whoever listens to the source goes on with the new track, if
                // all of it is there. Its further outputs need the instrument.
                let whole = take.clips.is_empty() && take.slot.is_none() && take.range.is_none();
                // So does whoever goes by its notes.
                let stays = self.outs_of(i) > 0 || self.followed(i);
                if source == Source::Keep || !whole || stays {
                    new.routing.id = 0;
                }
            }
            Spot::Bus(_) | Spot::Folder(_) => {
                let folder = match take.spot {
                    Spot::Folder(id) => self.folder(id),
                    _ => None,
                };
                new.routing.side = take.side;
                let plain = Folder::default();
                let folder = folder.unwrap_or(&plain);
                new.folder = folder.parent;
                new.look = folder.look;
                new.stem.clone_from(&folder.stem);
                (new.volume, new.pan) = (1., 0.);
                new.routing.output = match self.leaves(take.spot) {
                    Ok(Some(own)) => own,
                    _ => self.folder_output(folder.parent),
                };
                let id = match take.spot {
                    Spot::Bus(id) => id,
                    _ => folder.bus,
                };
                let Some(b) = self.routing.bus(id).filter(|_| !take.returns) else {
                    return;
                };
                if b.stem.is_some() {
                    new.stem.clone_from(&b.stem);
                }
                new.routing.output = b.output;
                new.routing.sends = b.sends.clone();
                new.curves = b
                    .curves
                    .iter()
                    .filter(|c| behind(&c.param))
                    .cloned()
                    .collect();
                if !after {
                    (new.volume, new.pan) = (b.gain as f64, b.pan as f64);
                    new.sweeps = launcher::sweeps::only(&b.sweeps, behind);
                    let own = bounce::carried(&b.modulation, &b.curves);
                    new.modulation = own.0;
                    new.curves.extend(own.1);
                }
            }
        }
    }
    /// Silence what a new track plays now.
    fn hush(&mut self, spot: Spot, own: &[&Take]) -> Result<()> {
        let mute = |l: &mut Lane| (l.mute, l.solo) = (true, false);
        match spot {
            Spot::Track(i) => {
                let feeds = self.outs_of(i) > 0 || self.followed(i);
                let t = &mut self.tracks[i];
                for take in own.iter().filter(|t| t.slot.is_none()) {
                    // What lies under a clip stays unheard once that is mute.
                    match take.range {
                        Some(range) => t.cut_covered(range),
                        None => {
                            let spans = take.clips.iter().filter_map(|&j| t.lane.clips.get(j));
                            let spans: Vec<_> = spans.map(|c| (c.start, c.end())).collect();
                            spans.into_iter().for_each(|x| t.cut_covered(x));
                        }
                    }
                    let l = &mut t.lane;
                    if let Some((from, to)) = take.range {
                        let mut clips = vec![];
                        for c in &l.clips {
                            clips.extend(c.slice(0, from));
                            clips.extend(c.slice(from, to).map(|mut c| {
                                c.silent = true;
                                c
                            }));
                            clips.extend(c.slice(to, MAX_FRAMES));
                        }
                        l.clips = clips;
                    } else if take.clips.is_empty() {
                        mute(l);
                        if !feeds {
                            l.routing.id = 0;
                        }
                    } else {
                        for &j in &take.clips {
                            l.clips.get_mut(j).context("This clip is gone")?.silent = true;
                        }
                    }
                }
            }
            Spot::Bus(id) => {
                let bus = self.routing.buses.iter_mut().find(|b| b.id == id);
                bus.into_iter()
                    .for_each(|b| (b.mute, b.solo) = (true, false));
            }
            Spot::Folder(id) => {
                let range = own.iter().find_map(|t| t.range);
                let inside: Vec<usize> = {
                    let all = self.folder_tracks(id);
                    all.filter(|i| self.in_folder(*i, id)).collect()
                };
                if let Some((from, to)) = range {
                    for i in inside {
                        self.tracks[i].cut_covered((from, to));
                        let clips = &mut self.tracks[i].lane.clips;
                        let parts = clips.iter().flat_map(|c| {
                            let quiet = c.slice(from, to).map(|mut c| {
                                c.silent = true;
                                c
                            });
                            [c.slice(0, from), quiet, c.slice(to, MAX_FRAMES)]
                        });
                        *clips = parts.flatten().collect();
                    }
                    return Ok(());
                }
                let bus = self.folder(id).map_or(0, |f| f.bus);
                let returns = own.iter().any(|t| t.returns);
                let bus = self.routing.buses.iter_mut().find(|b| b.id == bus);
                match bus.filter(|_| !returns) {
                    Some(b) => (b.mute, b.solo) = (true, false),
                    // Without a bus, or with what goes past it.
                    None => inside.iter().for_each(|&i| mute(&mut self.tracks[i].lane)),
                }
            }
        }
        Ok(())
    }

    /// Put rendered audio in the place of what it was made of, and switch off
    /// what it has been through. The older state of the project has all of it.
    #[cfg(test)]
    pub fn in_place(&mut self, takes: &[Take]) -> Result<()> {
        self.take_place(takes, false).map(|_| ())
    }
    /// The same, and where the new clips are if they came back by themselves.
    /// With `keep` the clips that those were made of stay, switched off.
    pub fn take_place(&mut self, takes: &[Take], keep: bool) -> Result<Vec<(usize, Place)>> {
        let mut made = vec![];
        let mut tracks = vec![];
        for take in takes {
            let Spot::Track(i) = take.spot else {
                bail!("Bounce a folder or bus to a new track")
            };
            if !tracks.contains(&i) {
                tracks.push(i);
            }
        }
        ensure!(!tracks.is_empty(), "Nothing was bounced");
        let end = self.end();
        for i in tracks {
            let own: Vec<&Take> = takes.iter().filter(|t| t.spot == Spot::Track(i)).collect();
            match own[0].alone {
                true => {
                    let places = self.put_alone(i, &own, keep)?;
                    made.extend(places.into_iter().map(|p| (i, p)));
                }
                false => self.replace(i, &own)?,
            }
        }
        // What rings on past the end is part of the song from here on.
        if let Some(name) = (self.end() > end).then(|| modulation::spans(self)).flatten() {
            bail!(
                "A modulator of {name} follows the whole song, which the tail makes longer. \
                 Bounce it without a tail, or to a file",
                name);
        }
        Ok(made)
    }
    fn replace(&mut self, i: usize, own: &[&Take]) -> Result<()> {
        let point = own[0].point;
        let all = self.works(i, point);
        let bpm = self.pace();
        let t = self.tracks.get_mut(i).context("Choose a track")?;
        t.pour(bpm)?;
        let t = &self.tracks[i];
        let l = &t.lane;
        let count: u64 = own
            .iter()
            .flat_map(|t| &t.printed.prints)
            .map(Print::len)
            .sum();
        // Audio that clips still play stays where it is.
        let mut keep = t.media.frames;
        if keep + count > MAX_MEDIA {
            let kept = |c: &&Clip| !c.heard() || !all || point == Point::Raw && c.past;
            let slots = l.slots.iter().flatten().flatten();
            let used = l.clips.iter().chain(slots).filter(kept).map(elastic::used);
            keep = used.max().unwrap_or(0);
        }
        ensure!(
            keep + count <= MAX_MEDIA,
            "A track holds up to 24 hours of audio"
        );
        let mut build = Build::new(&t.media, keep);
        let mut clips = vec![];
        let mut slots = vec![];
        // Curves of clips act behind the instrument, on devices that stay on.
        let notes = t.sequence().is_ok();
        let left = |p: &Param| match point {
            Point::Raw => !bounce::printed_with(p, notes),
            _ => ahead(point, p),
        };
        for take in own {
            for print in &take.printed.prints {
                let offset = build.frames();
                attach(&mut build, &take.printed, print)?;
                let mut c = self.printed_clip(i, take, print, offset)?;
                c.curves.retain(|x| left(&x.param));
                if let Some(slot) = take.slot {
                    slots.push((slot, c));
                    continue;
                }
                clips.push(c);
            }
        }
        // What was not printed goes on beside it.
        let gone = |j: usize, c: &Clip| {
            let chosen = own.iter().any(|t| t.clips.contains(&j));
            let whole = own
                .iter()
                .any(|t| t.slot.is_none() && t.clips.is_empty() && t.range.is_none());
            c.heard() && (all || chosen || whole) && !(point == Point::Raw && c.past)
        };
        let range = own.iter().find_map(|t| t.range).filter(|_| !all);
        // Notes along a changing tempo have their audio at one tempo. Only
        // clips that are not heard are left of those.
        let bpm = t.sequence().ok().map(|q| q.bpm);
        for (j, c) in l.clips.iter().enumerate() {
            if gone(j, c) || c.is_blank() {
                continue;
            }
            if let Some(bpm) = bpm.filter(|_| !c.audio) {
                // It has to be audio as well now, every round of it.
                clips.extend(t.written_out(&c.loose(bpm, l.swing)));
                continue;
            }
            match range.filter(|_| c.heard()) {
                Some((from, to)) => {
                    clips.extend(c.slice(0, from));
                    clips.extend(c.slice(to, MAX_FRAMES));
                }
                None => clips.push(c.clone()),
            }
        }
        clips.sort_by_key(|c| c.start);
        let media = Arc::new(build.finish()?);
        let t = &mut self.tracks[i];
        t.media = media;
        let notes = bpm.is_some();
        t.lane.has_appended_audio = true;
        t.lane.clips = clips;
        t.lane.all_clips_mut().for_each(|c| c.audio = false);
        t.lane.settle_clips();
        for (slot, c) in slots {
            self.put_slot(i, slot, Some(c))?;
        }
        if all {
            self.tracks[i].lane.rest_up_to(point, notes);
        }
        Ok(())
    }
}

fn attach(build: &mut Build, printed: &Printed, print: &Print) -> Result<()> {
    for &(from, len) in &print.parts {
        build.attach(&printed.tape, from, len)?;
    }
    Ok(())
}
/// Launch a printed clip as the one it was made of.
fn launch_like(new: &mut Clip, old: &Clip) {
    let (a, b) = old.loop_range();
    new.launch = old.launch.clone();
    new.comment = old.comment.clone();
    new.straight = old.straight;
    if old.cue().looped && (new.len != old.len || old.cue().loop_len != 0) {
        // The same loop, whatever rings on behind it. A clip that another one
        // covers in part has only what was heard of it.
        let most = new.len.saturating_sub(a);
        new.set_cue(|c| (c.loop_len, c.looped) = ((b - a).min(most), most > 0));
    }
}

impl Lane {
    /// Deactivate all that a printed signal has been through, `notes` if a
    /// sequence was played. Every device keeps its settings and whether it was
    /// on, for whoever reactivates it, and takes nothing until then.
    fn rest_up_to(&mut self, point: Point, notes: bool) {
        if self.plugin.as_ref().is_some_and(|p| p.instrument()) {
            // There are no notes for it. It cannot start on this track.
            (self.bypass, self.rest.plugin) = (true, true);
        }
        self.players.iter_mut().for_each(|p| p.off = true);
        // A container goes as a whole, and what is in it stays as it was.
        if let Some(r) = &mut self.rig {
            r.off = true;
        }
        let patch = self.modular != Default::default();
        self.rest.patch |= patch && notes;
        if point != Point::Raw {
            self.rest.plugin |= self.plugin.is_some();
            self.rest.patch |= patch;
            self.sound.modules.iter_mut().for_each(|m| m.off = true);
            self.chain.iter_mut().for_each(|d| d.off = true);
            self.fx = Fx::Dry;
            (self.depth, self.pan_depth) = (0., 0.);
            self.automation.clear();
            self.pan_curve.clear();
            self.routing.dynamics.key = Key::None;
        }
        let through = |p: &Param| match p {
            Param::Send(_) => false,
            Param::Tremolo | Param::AutoPan | Param::Sidechain(_) => true,
            p => p.envelope() || point == Point::Strip && p.strip(),
        };
        if point != Point::Raw {
            self.curves.retain(|c| !through(c.param.base()));
            self.sweeps = launcher::sweeps::only(&self.sweeps, |p| !through(p.base()));
            for m in &mut self.modulation.list {
                m.routes.retain(|r| !through(&r.to));
            }
        }
        if point == Point::Strip {
            (self.volume, self.pan, self.send) = (1., 0., 0.);
            self.group = 0;
        }
        // Those that still move something stay awake, wherever they lived.
        let left = |p: &Param| match point {
            Point::Raw => !bounce::printed_with(p, notes),
            _ => ahead(point, p),
        };
        let left = bounce::needed(&self.modulation, left);
        for i in 0..self.modulation.list.len() {
            let m = &self.modulation.list[i];
            let still = left.list.iter().any(|x| x.id == m.id);
            if still && (self.homeless(m) || matches!(m.home, Home::Notes(_)) && notes) {
                self.modulation.list[i].home = Home::Track;
            }
        }
    }
}

#[cfg(test)]
mod tests;
