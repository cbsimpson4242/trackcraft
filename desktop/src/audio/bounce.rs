// SPDX-License-Identifier: GPL-3.0-or-later
//! What one point of the mix plays, as the engine makes it.
//!
//! A bounce runs the whole song just as an export does, from its start, so
//! that sidechains, modulators, delay lines and plug-ins are where they are in
//! live play. All that is taken is a copy of the signal at one point. How late
//! that point is behind the cursor is known, and made up for.
//!
//! What it gives lies in a scratch file that is gone when nobody holds it.
//!
//! Every trim of a stem type is on meanwhile, as whoever listens to one of its
//! members behind the fader is to hear it as in the song. A new track has the
//! trim of its type ahead of it, though. So its sound is taken ahead of that,
//! or where the trim is further inside, it is taken out again at the end.
use super::{
    mastering::{Progress, Stage},
    sound::Wait,
    *,
};
use session::{launcher::BLEND, takes::Tape};
use crate::session::stemtypes::Type;
use std::{
    collections::VecDeque,
    io::{Read, Seek, SeekFrom, Write},
};

/// Quieter than -100 dB counts as silence behind the end.
const SILENCE: f32 = 1e-5;
/// Echoes may lie so many seconds apart before a tail is taken to be over.
const HOLD: u64 = 4;
/// The longest tail in frames of a project, unless a plug-in asks for more.
pub const CEILING: u64 = 30 * session::RATE as u64;
/// Two rounds of a loop that differ by less sound the same.
const SAME: f32 = 1. / 131_072.;
/// How many seconds a loop has to settle that never repeats itself.
const SETTLE: u64 = 20;

/// A slot has no place in the song, which is all that hardware has played.
pub const NO_SLOTS: &str = "Hardware plays the song in real time, but not a slot. Bounce the slot \
     before its devices, or record the master while it plays";

/// Where the sound is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Point {
    /// Clips, or what the instrument makes of the notes.
    Raw,
    /// Behind all devices. A send ahead of the fader takes the same.
    #[default]
    Devices,
    /// Behind volume, pan and the room as well.
    Strip,
}
impl Point {
    pub const ALL: [Self; 3] = [Self::Raw, Self::Devices, Self::Strip];
    pub fn name(self) -> &'static str {
        match self {
            Self::Raw => "Before devices",
            Self::Devices => "Before fader",
            Self::Strip => "After fader",
        }
    }
}

/// Whose sound it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Track(usize),
    Bus(u16),
    /// All that leaves a folder.
    Folder(u16),
}

/// Frames of the performance to take. Those from `to` up to `limit` are a tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub from: u64,
    pub to: u64,
    pub limit: u64,
    /// End the tail once it is silent.
    pub quiet: bool,
    /// All that is heard of the channel is wanted, also where nothing was put
    /// for it to play: what sounds since the last cut comes along, and it is
    /// not over before this frame.
    pub all: Option<u64>,
}
#[derive(Clone, Debug)]
pub struct Tap {
    pub spot: Spot,
    pub point: Point,
    /// With the returns of all buses that it sends to. Alone in its render.
    pub returns: bool,
    /// Its sound goes back to the track as a clip of audio, so it is taken
    /// where such a clip comes in: ahead of a patch that listens to the track,
    /// and behind the devices ahead of the dynamics.
    pub alone: bool,
    /// The type of the track that it goes onto, which turns it down by its trim
    /// once more. Its sound is taken without that one.
    pub trim: Option<Type>,
    /// In order, none over another.
    pub cuts: Vec<Cut>,
}

/// One stretch that was taken: where it is in the project, frames of a tape
/// that follow each other, and those of the engine if it has another rate.
#[derive(Clone)]
pub struct Print {
    pub from: u64,
    /// Frames of it that were heard before the cut began.
    pub lead: u64,
    pub tape: Tape,
    pub parts: Vec<(u64, u64)>,
    raw: Vec<(u64, u64)>,
}
impl Print {
    pub fn len(&self) -> u64 {
        self.parts.iter().map(|p| p.1).sum()
    }
}
/// What a tape of the engine has of one stretch, in frames of the engine.
#[derive(Debug, PartialEq)]
struct Rough {
    from: u64,
    lead: u64,
    parts: Vec<(u64, u64)>,
}
pub struct Printed {
    /// The rate of the engine that played it.
    own: Rate,
    /// Its frames.
    tape: Tape,
    pub prints: Vec<Print>,
}
/// The last frame of a project that begins no later than one of the engine, or
/// with `up` the first that begins no earlier.
fn beside(own: Rate, frame: u64, up: bool) -> u64 {
    let near = own.back(frame);
    match own.long(near).cmp(&frame) {
        std::cmp::Ordering::Less if up => near + 1,
        std::cmp::Ordering::Greater if !up => near - 1,
        _ => near,
    }
}
impl Printed {
    /// `cuts` are the places in the project that the prints were asked for.
    fn new(own: Rate, tape: Tape, all: Vec<Rough>, cuts: &[Cut], dir: &Path) -> Result<Self> {
        let mut out = Self { own, tape, prints: vec![] };
        for (Rough { from, lead, parts }, cut) in all.into_iter().zip(cuts) {
            if own == Rate::FILE {
                out.prints.push(Print {
                    from,
                    lead,
                    tape: out.tape.clone(),
                    parts,
                    raw: vec![],
                });
                continue;
            }
            let len: u64 = parts.iter().map(|p| p.1).sum();
            // Asked for by the project, or found by the engine.
            let first = match lead {
                0 => cut.from,
                _ => beside(own, from, false),
            };
            let known = [cut.to, cut.limit].into_iter();
            let end = known.filter(|x| own.long(*x) == from + len).max();
            let end = end.unwrap_or_else(|| beside(own, from + len, true));
            let tape = Tape::at_rate(dir, own)?;
            let file = tape.original()?.context("Missing original audio")?;
            let mut file = BufWriter::with_capacity(1 << 17, file);
            for _ in own.long(first)..from {
                file.write_all(&[0; 8])?;
            }
            out.pieces(&parts, |pcm| {
                pcm.iter().try_for_each(|x| file.write_all(&x.to_le_bytes()))?;
                Ok(())
            })?;
            file.flush()?;
            tape.derive(first, end - first)?;
            out.prints.push(Print {
                from: first,
                lead: cut.from - first,
                tape,
                parts: vec![(0, end - first)],
                raw: parts,
            });
        }
        Ok(out)
    }
    /// Offer the sound of one print in small pieces, as the engine played it.
    pub fn each(&self, print: &Print, f: impl FnMut(&[f32]) -> Result<()>) -> Result<()> {
        self.pieces(self.raw(print), f)
    }
    fn raw<'a>(&self, print: &'a Print) -> &'a [(u64, u64)] {
        match self.own == Rate::FILE {
            true => &print.parts,
            false => &print.raw,
        }
    }
    fn pieces(
        &self,
        parts: &[(u64, u64)],
        mut f: impl FnMut(&[f32]) -> Result<()>,
    ) -> Result<()> {
        let mut file = self.tape.file()?;
        let mut raw = vec![0; BLOCK * 16 * 8];
        let mut pcm = Vec::with_capacity(raw.len() / 4);
        for &(from, len) in parts {
            file.seek(SeekFrom::Start(from * 8))?;
            let mut left = len * 8;
            while left > 0 {
                let n = left.min(raw.len() as u64) as usize;
                file.read_exact(&mut raw[..n])?;
                pcm.clear();
                pcm.extend(floats(&raw[..n]));
                f(&pcm)?;
                left -= n as u64;
            }
        }
        Ok(())
    }
}
fn floats(raw: &[u8]) -> impl Iterator<Item = f32> + '_ {
    let all = raw.chunks_exact(4);
    all.map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// What a source plays ahead of its devices, until the bounce has read it.
pub(super) struct Ear {
    /// Behind the modular patch, where that plays the notes.
    patched: bool,
    at: u64,
    pcm: Vec<f32>,
}
impl Ear {
    /// `at` counts performance frames.
    pub fn hear(&mut self, patched: bool, at: u64, pcm: &[f32]) {
        if patched == self.patched {
            if self.pcm.is_empty() {
                self.at = at;
            }
            self.pcm.extend_from_slice(pcm);
        }
    }
}

/// Make a point heard whatever the switches of the mix say. Everything else
/// stays as it is, for whoever listens to it.
fn open(s: &mut Session, taps: &[Tap]) {
    for t in &mut s.tracks {
        t.lane.solo = false;
    }
    for b in &mut s.routing.buses {
        b.solo = false;
    }
    for tap in taps {
        match tap.spot {
            Spot::Track(i) => {
                let lane = &mut s.tracks[i].lane;
                lane.mute = false;
                if tap.point == Point::Raw {
                    // This is ahead of the way in that they have.
                    lane.all_clips_mut().for_each(|c| c.past = false);
                }
                // Tracks that are turned all the way down are not even read.
                if tap.point != Point::Strip && lane.volume == 0. {
                    lane.volume = 1.;
                }
            }
            Spot::Bus(id) => {
                let bus = s.routing.buses.iter_mut().find(|b| b.id == id);
                bus.into_iter().for_each(|b| b.mute = false);
            }
            Spot::Folder(_) => {}
        }
    }
}
/// How long plug-ins ring on behind the song.
pub fn rings(s: &Session) -> u64 {
    hosted::longest(s, false)
}
/// Modulators that a new track takes over with its mixer strip, and the curves
/// of those.
pub fn carried(
    m: &modulation::Modulators,
    curves: &[automation::Curve],
) -> (modulation::Modulators, Vec<automation::Curve>) {
    let m = m.carried();
    let own = curves.iter().filter(|c| m.has(c.param.base()));
    let own = own.cloned().collect();
    (m, own)
}
/// Modulators that lead to parameters which still act on a printed signal.
pub fn needed(
    m: &modulation::Modulators,
    still: impl Fn(&automation::Param) -> bool,
) -> modulation::Modulators {
    m.leading(still)
}
/// Whether a parameter acts ahead of the devices of a track, and so is part of
/// what is printed there, `notes` if the track plays any.
pub fn printed_with(p: &automation::Param, notes: bool) -> bool {
    use automation::Param::{Edge, Node, NoteNode, Notes, Rig, Within};
    // The patch of a track with notes is its instrument.
    let p = p.base();
    p.played()
        // Chains sound ahead of the devices of the track.
        || matches!(p, Within { .. } | Rig(_) | Edge { .. })
        || matches!(p, Notes { .. } | NoteNode { .. })
        || notes && matches!(p, Node { .. })
}
/// Whether a track sounds without being switched on for a bounce.
pub fn sounds(s: &Session, track: usize) -> bool {
    let lane = &s.tracks[track].lane;
    !lane.mute && lane.volume != 0.
}

/// The one channel whose sound a tap is, if there is one.
fn sole(s: &Session, tap: &Tap) -> Option<usize> {
    let node = |id: u16| Some(s.tracks.len() + s.routing.index(id)?);
    match (tap.spot, tap.point) {
        _ if tap.returns => None,
        (Spot::Track(i), _) => Some(i),
        (Spot::Bus(id), _) => node(id),
        (Spot::Folder(id), point) => match s.folder(id)?.bus {
            bus if bus != 0 && point != Point::Strip => node(bus),
            _ => match folder_nodes(s, id)[..] {
                [one] => Some(one),
                _ => None,
            },
        },
    }
}
/// The side of the crossfader that printed sound still has ahead of it. Where
/// several channels came together, the crossfader is in the sound already.
pub fn side(s: &Session, tap: &Tap) -> Option<routing::Side> {
    let i = sole(s, tap)?;
    match i.checked_sub(s.tracks.len()) {
        Some(b) => s.routing.buses[b].side,
        None => s.tracks[i].lane.routing.side,
    }
}
/// Where a graph has the signal of a tap.
enum Port {
    /// Ahead of the devices of a track, this many frames late.
    Ear(usize, u64),
    /// Behind the devices, with or without what the dynamics do.
    Pre(usize, Wait, bool),
    /// Nodes that leave together.
    Nodes(Vec<usize>),
    /// One behind its fader and ahead of the crossfader.
    Post(usize),
    /// The same ahead of the trim of its stem type.
    Plain(usize),
    Bus(usize),
}
/// Undoes the trim that the printed sound goes through again.
struct Undo {
    of: usize,
    /// The gains since the frame that was taken last, as they were and as they
    /// would be in the song.
    gains: VecDeque<(f32, f32)>,
}
/// Where that leaves more than this behind, it cannot be undone: -50 dBFS.
const LEFT: f32 = 3e-3;
impl Undo {
    /// For a port that has the trim of this type in it. One that has it only at
    /// its very end is moved ahead of that.
    fn new(g: &mut Graph, port: &mut Port, returns: bool, of: &Type) -> Option<Self> {
        let router = g.router.as_mut()?;
        match port {
            Port::Ear(..) | Port::Pre(..) | Port::Plain(_) => return None,
            Port::Bus(i) if router.trimmed(*i, of) => return None,
            Port::Nodes(all) if all.len() == 1 && !returns && router.trimmed(all[0], of) => {
                router.lay_plain(all[0]);
                *port = Port::Plain(all[0]);
                return None;
            }
            Port::Post(i) if router.trimmed(*i, of) => {
                router.lay_plain(*i);
                *port = Port::Plain(*i);
                return None;
            }
            _ => {}
        }
        let of = g.desk.trims.hold_up(of)?;
        let gains = VecDeque::new();
        Some(Self { of, gains })
    }
    /// What begins with the frame `first` and is as late as that says. True if
    /// something is heard where the trim is all the way down.
    fn run(&mut self, g: &Graph, first: i64, pcm: &mut [f32], cuts: &[Cut]) -> bool {
        self.gains.extend(g.desk.trims.held(self.of));
        // Counted from the front of the queue to the first of these frames.
        let skip = self.gains.len() as i64 - (g.now as i64 - first);
        let mut left = false;
        for (k, f) in pcm.chunks_exact_mut(2).enumerate() {
            let at = usize::try_from(skip + k as i64).ok();
            let Some(&(gain, meant)) = at.and_then(|at| self.gains.get(at)) else {
                continue;
            };
            if meant < gain {
                let lost = f[0].abs().max(f[1].abs()) * (1. - meant / gain);
                let at = first + k as i64;
                let inside = |c: &Cut| (c.from as i64..c.limit as i64).contains(&at);
                left |= lost > LEFT && cuts.iter().any(inside);
            }
            f[0] /= gain;
            f[1] /= gain;
        }
        let done = (skip + pcm.len() as i64 / 2).clamp(0, self.gains.len() as i64);
        self.gains.drain(..done as usize);
        left
    }
}
impl Port {
    fn new(g: &mut Graph, s: &Session, tap: &Tap) -> Result<Self> {
        let tracks = s.tracks.len();
        let node = |id: u16| s.routing.index(id).map(|b| tracks + b);
        if tap.returns {
            let inside = match tap.spot {
                Spot::Track(i) => vec![i],
                Spot::Bus(id) => vec![node(id).context("This bus is gone")?],
                Spot::Folder(id) => folder_nodes(s, id),
            };
            if let Some(router) = &mut g.router {
                router.only(&inside);
                let main = s.routing.main;
                let all = (0..router.len()).filter(|&i| router.meets(i, main));
                return Ok(Self::Nodes(all.collect()));
            }
        }
        if let (Point::Strip, Some(i), Some(_)) = (tap.point, sole(s, tap), side(s, tap)) {
            return Ok(Self::Post(i));
        }
        let bus = |g: &mut Graph, id: u16| -> Result<Self> {
            let i = node(id).context("This bus is gone")?;
            if let Some(router) = &mut g.router {
                router.lay_bare(i);
            }
            Ok(Self::Bus(i))
        };
        Ok(match (tap.spot, tap.point) {
            (Spot::Track(i), Point::Raw) => {
                let source = g.sources.get_mut(i).context("Choose a track")?;
                let t = &s.tracks[i];
                source.ear = Some(Box::new(Ear {
                    patched: match tap.alone {
                        true => source.patched(),
                        false => {
                            let notes = t.sequence().is_ok();
                            !source.instrument && t.lane.modular.active() && notes
                        }
                    },
                    at: 0,
                    pcm: vec![],
                }));
                let host = source.host.as_ref().filter(|_| source.instrument);
                let late = host.map_or(0, |h| h.latency() as u64);
                let fed = if source.feed.is_some() {
                    BLOCK as u64
                } else {
                    0
                };
                // Chains that wait for other tracks are late as well.
                let chains = source.rig.as_ref().map_or(0, |r| r.late as u64);
                Self::Ear(i, late + fed + chains)
            }
            (Spot::Track(i), Point::Devices) => {
                g.mixer.keep(i);
                let mut wait = 0;
                if let Some(router) = &mut g.router {
                    router.listen(i);
                    wait = router.late(i).1;
                }
                Self::Pre(i, Wait::new(wait), !tap.alone)
            }
            (Spot::Track(i), Point::Strip) => Self::Nodes(vec![i]),
            (Spot::Bus(id), Point::Strip) => Self::Nodes(vec![node(id).context("No such bus")?]),
            (Spot::Bus(id), _) => bus(g, id)?,
            (Spot::Folder(id), point) => match s.folder(id).map(|f| f.bus) {
                Some(own) if own != 0 && point != Point::Strip => bus(g, own)?,
                _ => Self::Nodes(folder_nodes(s, id)),
            },
        })
    }
    /// Hand over what the last block brought: the first frame, and the sound.
    fn read(&mut self, g: &mut Graph, frames: usize, out: &mut Vec<f32>) -> i64 {
        out.clear();
        let first = g.now as i64 - frames as i64;
        let len = frames * 2;
        match self {
            Self::Ear(i, late) => {
                let Some(ear) = g.sources[*i].ear.as_mut() else {
                    return first;
                };
                std::mem::swap(&mut ear.pcm, out);
                ear.at as i64 - *late as i64
            }
            Self::Pre(i, wait, turned) => {
                out.extend_from_slice(&g.mixer.heard(*i).unwrap_or(&[])[..len]);
                wait.run(out);
                let Some(router) = &g.router else {
                    return first;
                };
                if let Some(gains) = router.gains(*i).filter(|_| *turned) {
                    for (f, g) in out.chunks_exact_mut(2).zip(gains) {
                        f.iter_mut().for_each(|x| *x *= g);
                    }
                }
                first - router.late(*i).0 as i64
            }
            Self::Bus(i) => {
                let Some(router) = &g.router else {
                    return first;
                };
                out.extend_from_slice(&router.bare(*i)[..len]);
                first - router.late(*i).0 as i64
            }
            Self::Post(i) => {
                let Some(router) = &g.router else {
                    return first;
                };
                out.extend_from_slice(&router.track(*i)[..len]);
                first - router.late(*i).0 as i64
            }
            Self::Plain(i) => {
                let Some(router) = &g.router else {
                    return first;
                };
                out.extend_from_slice(&router.plain(*i)[..len]);
                first - router.late(*i).0 as i64
            }
            Self::Nodes(all) => {
                out.resize(len, 0.);
                let Some(router) = &g.router else {
                    for &i in all.iter() {
                        let stem = g.mixer.stem(i).unwrap_or(&[]);
                        let post = g.sources[i].post.iter();
                        let post = post.map(|p| if g.routed { *p } else { 1. });
                        for ((y, x), p) in
                            out.chunks_exact_mut(2).zip(stem.chunks_exact(2)).zip(post)
                        {
                            y[0] += x[0] * p;
                            y[1] += x[1] * p;
                        }
                    }
                    return first;
                };
                for &i in all.iter() {
                    for (y, x) in out.iter_mut().zip(router.stem(i)) {
                        *y += x;
                    }
                }
                let lead = all.iter().map(|&i| router.lead.max(router.late(i).0));
                first - lead.max().unwrap_or(0) as i64
            }
        }
    }
}
/// Tracks and buses of a folder whose sound leaves it.
fn folder_nodes(s: &Session, id: u16) -> Vec<usize> {
    let count = s.tracks.len();
    let mut all: Vec<_> = (0..count).filter(|i| s.in_folder(*i, id)).collect();
    let inner = s.folders.iter();
    let inner = inner.filter(|f| f.bus != 0 && s.folder_path(f.id).contains(&id));
    all.extend(inner.filter_map(|f| Some(count + s.routing.index(f.bus)?)));
    let leaves = |i: &usize| {
        let out = match i.checked_sub(count) {
            Some(b) => s.routing.buses[b].output,
            None => s.tracks[*i].lane.routing.output,
        };
        match out {
            routing::Output::Bus(to) => {
                let to = s.routing.index(to).map(|b| count + b);
                to.is_none_or(|to| !all.contains(&to))
            }
            routing::Output::Master | routing::Output::Port(_) => true,
            // Heard as a key only, unless it is the folder that was chosen.
            routing::Output::Off => {
                let own = s.folder(id).and_then(|f| s.routing.index(f.bus));
                own.is_some_and(|b| *i == count + b)
            }
        }
    };
    let out = all.iter().filter(|i| leaves(i)).copied();
    out.collect()
}

/// Where the parts of a folder that leave it go.
pub fn folder_outputs(s: &Session, id: u16) -> Vec<routing::Output> {
    let output = |i: usize| match i.checked_sub(s.tracks.len()) {
        Some(b) => s.routing.buses[b].output,
        None => s.tracks[i].lane.routing.output,
    };
    folder_nodes(s, id).into_iter().map(output).collect()
}
/// Tracks and buses whose hardware is part of what a tap takes, by position.
/// None of it is ahead of the devices of a track.
fn wired(s: &Session, tap: &Tap) -> Result<Vec<usize>> {
    let tracks = s.tracks.len();
    let owners = io::bay::spots(s).into_iter().filter(|x| x.from.is_some());
    let node = |owner: automation::Owner| match owner.host() {
        automation::Owner::Track(i) => Some(i),
        automation::Owner::Bus(id) => Some(tracks + s.routing.index(id)?),
        _ => None,
    };
    let mut owners: Vec<_> = owners.filter_map(|x| node(x.owner)).collect();
    owners.dedup();
    if owners.is_empty() {
        return Ok(owners);
    }
    let bus = |id: u16| s.routing.index(id).map(|b| tracks + b);
    let (full, raw) = match (tap.spot, tap.point) {
        _ if tap.returns => ((0..tracks + s.routing.buses.len()).collect(), vec![]),
        (Spot::Track(i), Point::Raw) => (vec![], vec![i]),
        (Spot::Track(i), _) => (vec![i], vec![]),
        (Spot::Bus(id), _) => (bus(id).into_iter().collect(), vec![]),
        (Spot::Folder(id), _) => {
            let mut all = folder_nodes(s, id);
            all.extend(s.folder(id).and_then(|f| bus(f.bus)));
            (all, vec![])
        }
    };
    let heard = routing::upstream(s, &full, &raw)?;
    owners.retain(|&i| heard[i]);
    Ok(owners)
}
/// Names of the tracks and buses with hardware that taps of `s` cannot do
/// without. What such hardware gives back is only known for the song as it is,
/// so this refuses a render of `s` in which it would be fed anything else than
/// in `song`.
pub fn hardware(song: &Session, s: &Session, taps: &[Tap]) -> Result<Vec<String>> {
    let (song, awake) = (song.awake(), s.awake());
    let mut render = awake.clone().into_owned();
    open(&mut render, taps);
    let mut all: Vec<usize> = vec![];
    for tap in taps {
        all.extend(wired(&awake, tap)?);
    }
    all.sort_unstable();
    all.dedup();
    let tracks = awake.tracks.len();
    let name = |i: usize| match i.checked_sub(tracks) {
        None => awake.tracks[i].lane.name.clone(),
        Some(b) => awake.routing.buses[b].name.clone(),
    };
    for &i in &all {
        let feeds = routing::upstream(&awake, &[i], &[])?;
        for (k, _) in feeds.iter().enumerate().filter(|(_, x)| **x) {
            let (clips, heard) = match k.checked_sub(tracks) {
                None => {
                    let of = |s: &Session| {
                        let l = &s.tracks[k].lane;
                        (l.mute, l.volume == 0.)
                    };
                    // Its own devices never hear what comes in behind them.
                    let all = |s: &Session| {
                        let all = s.tracks[k].lane.clips.iter();
                        all.filter(|c| k != i || !c.past).cloned().collect::<Vec<_>>()
                    };
                    (all(&song) == all(&render), of(&song) == of(&render))
                }
                Some(b) => {
                    let mute = |s: &Session| s.routing.buses[b].mute;
                    (true, mute(&song) == mute(&render))
                }
            };
            ensure!(
                clips,
                "The hardware of {what} plays the whole song in real time, not single clips of it. \
                 Bounce the whole track, or a marked time without a tail",
                what = name(i)
            );
            ensure!(
                heard,
                "{what} is not heard now, so the hardware of {with} would not hear it either. Turn it on \
                 first",
                what = name(k),
                with = name(i)
            );
        }
        let solo = |s: &Session| {
            s.tracks.iter().any(|t| t.lane.solo) || s.routing.buses.iter().any(|b| b.solo)
        };
        ensure!(
            i < tracks || !solo(&song),
            "The hardware of {what} does not hear everything while something is soloed. Turn solo off \
             first",
            what = name(i)
        );
    }
    Ok(all.into_iter().map(name).collect())
}

/// Keeps what the cuts ask for of one signal.
struct Hand<'a> {
    cuts: &'a [Cut],
    tape: Tape,
    out: BufWriter<File>,
    /// Frames written, and the first one that has not come by.
    written: u64,
    next: u64,
    /// Where the cut under way begins in the tape, and the frame behind the
    /// last loud one of it.
    begun: u64,
    loud: u64,
    /// The first frame of it, once there is one, and the first that is in no
    /// earlier cut.
    start: Option<u64>,
    free: u64,
    /// How long a silence has to last.
    hold: u64,
    prints: Vec<Rough>,
}
impl<'a> Hand<'a> {
    fn new(cuts: &'a [Cut], dir: &Path, hold: u64) -> Result<Self> {
        let fits = |c: &Cut| c.from < c.to && c.to <= c.limit;
        ensure!(
            !cuts.is_empty()
                && cuts.iter().all(fits)
                && cuts.windows(2).all(|w| w[0].limit <= w[1].from),
            "Choose something to bounce"
        );
        let tape = Tape::new(dir)?;
        Ok(Self {
            cuts,
            out: BufWriter::with_capacity(1 << 17, tape.file()?),
            tape,
            written: 0,
            next: 0,
            begun: 0,
            loud: 0,
            start: None,
            free: 0,
            hold,
            prints: vec![],
        })
    }
    fn done(&self) -> bool {
        self.prints.len() == self.cuts.len()
    }
    /// The next frames, which may begin ahead of the song.
    fn take(&mut self, first: i64, pcm: &[f32]) -> Result<()> {
        let skip = (-first).clamp(0, pcm.len() as i64 / 2) as usize;
        let mut at = (first + skip as i64) as u64;
        let mut pcm = &pcm[skip * 2..];
        // Only a source that starts later than its song leaves a gap.
        if at > self.next && !pcm.is_empty() {
            let gap = vec![0.; BLOCK * 2];
            while self.next < at && !self.done() {
                let n = (at - self.next).min(BLOCK as u64);
                self.put(self.next, &gap[..n as usize * 2])?;
                self.next += n;
            }
        }
        let old = (self.next.max(at) - at).min(pcm.len() as u64 / 2);
        at += old;
        pcm = &pcm[old as usize * 2..];
        if !pcm.is_empty() {
            self.put(at, pcm)?;
            self.next = at + pcm.len() as u64 / 2;
        }
        Ok(())
    }
    fn put(&mut self, mut at: u64, mut pcm: &[f32]) -> Result<()> {
        while let Some(cut) = self.cuts.get(self.prints.len()).copied() {
            let end = at + pcm.len() as u64 / 2;
            let b = end.min(cut.limit);
            let from = match (self.start, cut.all) {
                (Some(_), _) => at,
                (None, Some(_)) => {
                    let near = at.max(self.free);
                    let loud = (near..b.min(cut.from)).find(|x| {
                        let k = (x - at) as usize * 2;
                        pcm[k].abs().max(pcm[k + 1].abs()) > SILENCE
                    });
                    loud.unwrap_or(cut.from).max(at)
                }
                (None, None) => cut.from,
            };
            let a = at.max(from);
            if a < b {
                self.start.get_or_insert(a);
                let part = &pcm[(a - at) as usize * 2..(b - at) as usize * 2];
                for (k, f) in part.chunks_exact(2).enumerate() {
                    ensure!(f[0].is_finite() && f[1].is_finite(), "Invalid mix sample");
                    if f[0].abs().max(f[1].abs()) > SILENCE {
                        self.loud = a + k as u64 + 1;
                    }
                    self.out.write_all(&f[0].to_le_bytes())?;
                    self.out.write_all(&f[1].to_le_bytes())?;
                }
                self.written += b - a;
            }
            let quiet = cut.quiet
                && end >= cut.to.max(cut.all.unwrap_or(0))
                && end - self.loud.max(cut.to) >= self.hold;
            if end < cut.limit && !quiet {
                return Ok(());
            }
            let all = self.written - self.begun;
            let from = self.start.take().unwrap_or(cut.from).min(cut.from);
            let len = match cut.quiet {
                true => (self.loud.max(cut.to) - from).min(all),
                false => all,
            };
            self.free = b;
            self.prints.push(Rough {
                from,
                lead: cut.from - from,
                parts: vec![(self.begun, len)],
            });
            self.begun = self.written;
            let Some(next) = self.cuts.get(self.prints.len()) else {
                return Ok(());
            };
            // The same frames may reach into the next one.
            let keep = match next.all {
                Some(_) => self.free.clamp(at, end),
                None => next.from.clamp(at, end),
            };
            pcm = &pcm[(keep - at) as usize * 2..];
            at = keep;
            self.loud = 0;
        }
        Ok(())
    }
    fn finish(mut self, own: Rate, cuts: &[Cut], dir: &Path) -> Result<Printed> {
        self.out.flush()?;
        Printed::new(own, self.tape, self.prints, cuts, dir)
    }
}

/// How far a bounce of several renders is.
#[derive(Clone, Copy)]
pub struct Share {
    pub done: u64,
    pub total: u64,
}

/// Frames a render has to run for these taps.
pub fn length(taps: &[Tap]) -> u64 {
    let ends = taps.iter().filter_map(|t| t.cuts.last());
    ends.map(|c| c.limit).max().unwrap_or(0)
}

impl Cut {
    /// The same for the engine.
    fn cast(&self, own: Rate) -> Self {
        Self {
            from: own.long(self.from),
            to: own.long(self.to),
            limit: own.long(self.limit),
            all: self.all.map(|x| own.long(x)),
            ..*self
        }
    }
}

/// Run the song once and keep what every tap asks for, in scratch files in
/// `dir`.
pub fn take(
    s: &Session,
    taps: &[Tap],
    dir: &Path,
    share: Share,
    progress: &Progress,
) -> Result<Vec<Printed>> {
    ensure!(
        taps.len() == 1 || taps.iter().all(|t| !t.returns),
        "Bounce returns on their own"
    );
    progress.step(Stage::Render, share.done, share.total)?;
    let mut s = s.awake().into_owned();
    open(&mut s, taps);
    let s = s.at_own();
    let own = s.rate;
    let hold = (HOLD * own.u64()).max(hosted::longest(&s, false));
    let cast = |t: &Tap| t.cuts.iter().map(|c| c.cast(own)).collect::<Vec<_>>();
    let cuts: Vec<_> = taps.iter().map(cast).collect();
    let hands = cuts.iter().map(|c| Hand::new(c, dir, hold));
    let mut hands = hands.collect::<Result<Vec<_>>>()?;
    let wired = taps.iter().map(|t| wired(&s, t));
    let wired = wired.collect::<Result<Vec<_>>>()?;
    // Hardware that is not heard at any of the taps may well be silent.
    let crane = match wired.iter().all(Vec::is_empty) {
        true => None,
        false => io::bay::offline(&s)?,
    };
    let bay = io::bay::Stage::enter(crane.as_ref().map(|c| c.bay.clone()));
    let mut g = Graph::new(&s, 0, false)?;
    drop(bay);
    g.crane = crane;
    g.pool = pool::Pool::offline(pool::threads());
    let ports = taps.iter().map(|t| Port::new(&mut g, &s, t));
    let mut ports = ports.collect::<Result<Vec<_>>>()?;
    let undo = ports.iter_mut().zip(taps);
    let undo = undo.map(|(p, t)| Undo::new(&mut g, p, t.returns, t.trim.as_ref()?));
    let mut undo: Vec<_> = undo.collect();
    // Everything late has to come out as well, and most tails end earlier.
    let end = (own.long(length(taps)) + g.behind()).min(own.most());
    g.cursor = Transport::new(0..end as i64).map_err(|_| anyhow!("Invalid bounce length"))?;
    let mut buf = [[0.; 2]; BLOCK];
    let mut pcm = Vec::with_capacity(BLOCK * 2);
    while !hands.iter().all(Hand::done) {
        progress.step(Stage::Render, share.done + own.back(g.now), share.total)?;
        let n = g.turn(&mut buf)?;
        if n == 0 {
            // At the very end of the longest song there is no more.
            for h in &mut hands {
                while !h.done() {
                    h.take(h.next as i64, &[0.; BLOCK * 2])?;
                }
            }
            break;
        }
        for (i, (port, hand)) in ports.iter_mut().zip(&mut hands).enumerate() {
            let first = port.read(&mut g, n, &mut pcm);
            if let Some(undo) = &mut undo[i] {
                let left = undo.run(&g, first, &mut pcm, hand.cuts);
                let of = taps[i].trim.as_ref().map_or(crate::lang::Name::Word(""), |t| t.name());
                ensure!(
                    !left,
                    "{spot_name} is heard while the trim of its type is all the way down, and would not be \
                     on a track of the type {of}. Turn the trim up first, or take the type away",
                    spot_name = s.spot_name(taps[i].spot),
                    of
                );
            }
            hand.take(first, &pcm)?;
        }
    }
    let all = hands.into_iter().zip(taps);
    all.map(|(h, t)| h.finish(own, &t.cuts, dir)).collect()
}
impl Graph {
    /// More frames than anything in it is late by.
    fn behind(&self) -> u64 {
        let lead = self.router.as_ref().map_or(0, |r| {
            let own = (0..r.len()).map(|i| r.late(i).0);
            own.max().unwrap_or(0).max(r.lead)
        });
        let hosts = self.sources.iter().filter_map(|s| s.host.as_ref());
        let hosts = hosts.map(|h| h.latency() as u64).max().unwrap_or(0);
        let rigs = self.sources.iter().filter_map(|s| s.rig.as_ref());
        let rigs = rigs.map(|r| r.late as u64).max().unwrap_or(0);
        lead as u64 + hosts + rigs + 4 * BLOCK as u64
    }
}

/// What a clip of the launcher plays, as a clip of the same shape: the way to
/// its loop, and a round of the loop that goes on from itself. A clip without
/// a loop is played once, with `tail` behind it.
pub fn take_slot(
    s: &Session,
    (track, slot): (usize, usize),
    (point, alone): (Point, bool),
    tail: Option<u64>,
    dir: &Path,
    share: Share,
    progress: &Progress,
) -> Result<Printed> {
    progress.step(Stage::Render, share.done, share.total)?;
    let trim = s.trim_ahead(Spot::Track(track));
    // The slot is played at the tempo of the song's start all the way, and
    // nothing comes in its place.
    let mut s = s.awake().at_one_tempo()?;
    let lane = &mut s.tracks.get_mut(track).context("Choose a track")?.lane;
    lane.follow = 0;
    for c in lane.slots.iter_mut().flatten().flatten() {
        c.set_cue(|c| c.next = None);
    }
    let tap = Tap {
        spot: Spot::Track(track),
        point,
        returns: false,
        alone,
        trim,
        cuts: vec![],
    };
    open(&mut s, std::slice::from_ref(&tap));
    ensure!(wired(&s, &tap)?.is_empty(), NO_SLOTS);
    let find = |s: &Session| {
        let clip = s.tracks[track].lane.slot(slot).cloned();
        clip.context("Choose a slot with a clip")
    };
    let plain = find(&s)?;
    let s = s.at_own();
    let clip = find(&s)?;
    let own = s.rate;
    let tail = tail.map(|t| own.long(t));
    let motion = session::launcher::Motion::new(&clip, s.bpm_at(0), s.rate);
    let (a, b) = clip.loop_range();
    let looped = clip.cue().looped;
    let entry = motion.entry();
    let turns = |n: u64| motion.plays(entry, n);
    // Raw sound of a loop is the same every time round, unless notes ring.
    let limit = match (looped, tail) {
        (true, Some(_)) => {
            let rounds = (2..=4096).find(|&n| turns(n) >= SETTLE * s.rate.u64()).unwrap_or(4096);
            turns(rounds.max(3))
        }
        (true, None) => turns(if entry > a { 2 } else { 1 }),
        (false, tail) => clip.len - entry + tail.unwrap_or(0).max(1),
    };
    let limit = limit.min(s.rate.most());
    let cut = Cut {
        from: 0,
        to: if looped { limit } else { clip.len - entry },
        limit,
        quiet: !looped && tail.is_some(),
        all: None,
    };
    let cuts = [if !looped && tail.is_none() {
        Cut {
            limit: cut.to,
            ..cut
        }
    } else {
        cut
    }];
    let hold = (HOLD * s.rate.u64()).max(hosted::longest(&s, false));
    let mut hand = Hand::new(&cuts, dir, hold)?;
    let mut g = Graph::new(&s, 0, false)?;
    g.pool = pool::Pool::offline(pool::threads());
    let (tx, _rx) = mpsc::channel();
    g.open_with(Some((Some(track), slot)), &tx);
    let mut port = Port::new(&mut g, &s, &tap)?;
    // A track by itself is always taken ahead of its trim.
    tap.trim.as_ref().and_then(|of| Undo::new(&mut g, &mut port, false, of));
    // Its tail may reach further than the song.
    g.end = g.end.max(limit + g.behind()).min(s.rate.most());
    let mut buf = [[0.; 2]; BLOCK];
    let mut pcm = Vec::with_capacity(BLOCK * 2);
    let mut rounds = 1;
    let mut steady = false;
    while !hand.done() && !steady {
        progress.step(Stage::Render, share.done + own.back(g.now.min(limit)), share.total)?;
        let n = g.turn(&mut buf)?;
        if n == 0 {
            while !hand.done() {
                hand.take(hand.next as i64, &[0.; BLOCK * 2])?;
            }
            break;
        }
        let first = port.read(&mut g, n, &mut pcm);
        hand.take(first, &pcm)?;
        // Once a round is just like the one before, so are all others.
        while looped && tail.is_some() && !steady && turns(rounds + 1) <= hand.next {
            rounds += 1;
            if rounds > 2 || entry <= a {
                hand.out.flush()?;
                steady = same(&hand.tape, &motion, entry, rounds)?;
            }
        }
    }
    hand.out.flush()?;
    let tape = hand.tape.clone();
    // The places in the project where it may end.
    let done = |end: u64, parts: Vec<(u64, u64)>| {
        let cut = Cut {
            from: 0,
            to: end,
            limit: end,
            ..cut
        };
        let all = Rough { from: 0, lead: 0, parts };
        Printed::new(own, tape.clone(), vec![all], &[cut], dir)
    };
    if !looped {
        let print = hand.prints.pop().context("Nothing was played")?;
        let mut parts = print.parts;
        if entry > 0 {
            // What comes before the entry is never heard.
            parts.insert(0, append(&tape, &vec![0.; entry as usize * 2])?);
        }
        return done(plain.len, parts);
    }
    let rounds = if steady || tail.is_none() {
        rounds.max(if entry > a { 2 } else { 1 })
    } else {
        (1..)
            .take_while(|&n| turns(n) <= hand.next)
            .last()
            .unwrap_or(1)
    };
    let mut parts = vec![];
    if a > 0 {
        let quiet = entry.min(a);
        if quiet > 0 {
            parts.push(append(&tape, &vec![0.; quiet as usize * 2])?);
        }
        if entry < a {
            parts.push((0, a - entry));
        }
    }
    // A late round, and rather one that has all of its frames than one that is
    // short to keep the tempo. An odd frame for that is left out.
    let size = b - a;
    let round = |n: u64| {
        let start = match n {
            1 => a.saturating_sub(entry),
            n => turns(n - 1),
        };
        (start, (turns(n) - start).min(size))
    };
    let whole = |n: &u64| round(*n).1 == size;
    let rounds = match rounds > 2 && !whole(&rounds) && whole(&(rounds - 1)) {
        true => rounds - 1,
        false => rounds,
    };
    let (start, have) = round(rounds);
    parts.push((start, have));
    if have < size {
        let last = read(&tape, start + have - 1, 1)?;
        parts.push(append(&tape, &last)?);
    }
    let blend = s.rate.long(BLEND);
    if !steady && tail.is_some() && rounds > 1 && size > 2 * blend && start >= blend {
        // It never repeats itself. Its end turns into what came before its
        // beginning, so that the seam is as smooth as live play.
        let n = blend.min(have);
        let mut end = read(&tape, start + have - n, n)?;
        let before = read(&tape, start - n, n)?;
        for (k, (x, y)) in end
            .chunks_exact_mut(2)
            .zip(before.chunks_exact(2))
            .enumerate()
        {
            let t = (k as f32 + 1.) / n as f32;
            x[0] += (y[0] - x[0]) * t;
            x[1] += (y[1] - x[1]) * t;
        }
        let last = parts.iter().position(|p| *p == (start, have));
        if let Some(i) = last {
            parts[i].1 -= n;
            parts.insert(i + 1, append(&tape, &end)?);
        }
    }
    parts.retain(|p| p.1 > 0);
    done(plain.loop_range().1, parts)
}
/// Whether round `n` of a loop sounds like the one before.
fn same(tape: &Tape, motion: &session::launcher::Motion, entry: u64, n: u64) -> Result<bool> {
    let turns = |n: u64| motion.plays(entry, n);
    if n < 3 {
        // The first round has no tail of another one in it.
        return Ok(false);
    }
    let (x, y, end) = (turns(n - 2), turns(n - 1), turns(n));
    let len = (y - x).min(end - y);
    let mut at = 0;
    while at < len {
        let n = (len - at).min(1 << 14);
        let (p, q) = (read(tape, x + at, n)?, read(tape, y + at, n)?);
        if p.iter().zip(&q).any(|(p, q)| (p - q).abs() > SAME) {
            return Ok(false);
        }
        at += n;
    }
    Ok(true)
}
fn read(tape: &Tape, from: u64, len: u64) -> Result<Vec<f32>> {
    use std::os::unix::fs::FileExt;
    let mut raw = vec![0; len as usize * 8];
    tape.file()?.read_exact_at(&mut raw, from * 8)?;
    Ok(floats(&raw).collect())
}
/// Put frames behind all others, and say where they are.
fn append(tape: &Tape, pcm: &[f32]) -> Result<(u64, u64)> {
    let mut file = tape.file()?;
    let from = file.seek(SeekFrom::End(0))? / 8;
    let raw: Vec<u8> = pcm.iter().flat_map(|x| x.to_le_bytes()).collect();
    file.write_all(&raw)?;
    Ok((from, pcm.len() as u64 / 2))
}

/// Write one print to a new file. It appears under its name once it is
/// complete, and never replaces another.
pub fn save(
    printed: &Printed,
    print: &Print,
    path: &Path,
    spec: mastering::Spec,
    progress: &Progress,
) -> Result<mastering::Report> {
    let frames = printed.raw(print).iter().map(|p| p.1).sum();
    mastering::write(path, spec, (frames, printed.own), progress, |out| {
        printed.each(print, |pcm| out(pcm))
    })
}

#[cfg(test)]
pub(crate) mod tests;
