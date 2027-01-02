// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking clips, tracks and scenes out of a project and into another one, or
//! back into the same. What was taken holds on to its audio, so it outlives
//! the project it is from.
use crate::lang::say;
use super::{
    folders::{copy_name, Folder, Place, MAX_FOLDERS},
    *,
};
use crate::audio::{
    automation::{Owner, Param},
    modulation,
    routing::{self, Bus, Key, Output},
};

/// Clips of one or more tracks, with times that count from the first one.
#[derive(Clone)]
pub struct Clips {
    /// Position of a track below the first one, the track, and its clips.
    pub lanes: Vec<(usize, Track, Vec<Clip>)>,
    pub len: u64,
    /// The curves above each of them, in the same order, if they go along.
    pub along: Vec<super::lanes::Bundle>,
    /// The lanes of folders over blocks that are here whole.
    pub blocks: Vec<super::lanes::groups::Lifted>,
}
/// Whole tracks, with their folders and what they are routed to.
#[derive(Clone)]
pub struct Tracks {
    pub tracks: Vec<Track>,
    pub(super) folders: Vec<Folder>,
    /// Buses of the folders, which come along.
    pub(super) own: Vec<Bus>,
    /// Lanes with automation of those buses.
    pub(super) shelves: Vec<super::lanes::Shelf>,
    /// The other buses of the project, to find the same ones elsewhere.
    pub(super) others: Vec<(u16, String)>,
    /// Tracks that something here listens to and that did not come along.
    pub(super) strangers: Vec<(u16, String)>,
}

/// Two sources hold the same audio in a range. Files that only look alike by
/// their peaks are read to be sure. What only one of them has the frames of the
/// file or the recording for is not the same at every rate.
pub(super) fn equal(a: &Media, b: &Media, from: u64, len: u64) -> bool {
    if !a.as_fine(b, from, from.saturating_add(len)) {
        return false;
    }
    if a.origin() == b.origin() && a.places(from, from + len) == b.places(from, from + len) {
        return true;
    }
    let read = || -> Result<bool> {
        let (mut x, mut y) = (a.reader()?, b.reader()?);
        let (mut p, mut q) = (vec![0f32; 1 << 15], vec![0f32; 1 << 15]);
        for at in (0..len).step_by(p.len() / 2) {
            let n = (len - at).min(p.len() as u64 / 2) as usize * 2;
            x.read(from + at, &mut p[..n])?;
            y.read(from + at, &mut q[..n])?;
            if p[..n] != q[..n] {
                return Ok(false);
            }
        }
        Ok(true)
    };
    from + len <= a.frames.min(b.frames) && read().unwrap_or(false)
}

/// Let the address of a send follow its bus. False if there is none.
fn follow_bus(param: &mut Param, bus: impl Fn(u16) -> Option<u16>) -> bool {
    if let Some(x) = param.sends_to_mut() {
        match bus(*x) {
            Some(new) => *x = new,
            None => return false,
        }
    }
    true
}
impl Tracks {
    /// One track by itself, and the names of buses that it asks for.
    pub(super) fn alone(track: Track, others: Vec<(u16, String)>) -> Self {
        Self {
            tracks: vec![track],
            folders: vec![],
            own: vec![],
            shelves: vec![],
            others,
            strangers: vec![],
        }
    }
    /// See which tracks something here listens to that are not here. One that
    /// is there by name only counts like any other.
    pub(super) fn meet(&mut self, from: &Session) {
        let mut names = heard::Names::default();
        let mut all: Vec<&mut dyn heard::Listens> = vec![];
        for t in &mut self.tracks {
            all.push(&mut t.lane);
        }
        for b in &mut self.own {
            all.push(b);
        }
        for one in all {
            let mut own = heard::Names::of(from, one);
            one.keys_mut(&mut |key| {
                if let Key::Track(id) = key {
                    let by_name = from.outside.iter().find(|x| x.0 == id);
                    own.tracks.extend(by_name.cloned());
                }
                Some(key)
            });
            names.tracks.extend(own.tracks);
        }
        let known = |id: u16| self.tracks.iter().any(|t| t.lane.routing.id == id);
        names.tracks.retain(|x| !known(x.0));
        names.tracks.sort_unstable();
        names.tracks.dedup();
        self.strangers = names.tracks;
    }
}

impl Session {
    pub fn lift_clips(&self, clips: &[(usize, usize)]) -> Result<Clips> {
        let (from, to) = self.clip_span(clips).context("Select a clip first")?;
        let mut sorted = clips.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.retain(|&(i, j)| {
            let clip = self.tracks[i].lane.clips.get(j);
            clip.is_some_and(|c| !c.is_blank())
        });
        let blocks = self.lift_blocks(&sorted, from);
        let first = sorted.first().map_or(0, |c| c.0);
        let mut lanes: Vec<(usize, Track, Vec<Clip>)> = vec![];
        let mut along = vec![];
        for (i, j) in sorted {
            let t = &self.tracks[i];
            let Some(c) = t.lane.clips.get(j).filter(|c| !c.is_blank()) else {
                continue;
            };
            let mut c = c.clone();
            if self.any_along() {
                // As long as it is heard, of which there is always some.
                let end = self.heard_end(i, j).max(c.start + 1);
                along.push(self.bundle(Owner::Track(i), (c.start, end)));
            }
            c.start -= from;
            match lanes.last_mut().filter(|l| l.0 == i - first) {
                Some(l) => l.2.push(c),
                None => lanes.push((i - first, t.clone(), vec![c])),
            }
        }
        Ok(Clips {
            lanes,
            len: to - from,
            along,
            blocks,
        })
    }
    /// Put clips at a frame, on `track` and the ones below it, whatever those
    /// hold. Where there is no track for them any more they bring one with the
    /// instrument and devices of the old. Returns where the clips are.
    pub fn drop_clips(
        &mut self,
        clips: &Clips,
        at: u64,
        track: usize,
    ) -> Result<Vec<(usize, usize)>> {
        ensure!(
            at + clips.len <= MAX_FRAMES,
            "The timeline has no room for this"
        );
        let mut out = vec![];
        let mut last = None;
        let mut carry = super::clips::Carry::default();
        for (below, from, list) in &clips.lanes {
            // As far below as it was, but never two of them on one track. Where
            // the tracks end sooner, on the next one that is like its own.
            let next = last.map_or(track, |l: usize| l + 1);
            let mut to = (track + below).max(next);
            if to >= self.tracks.len() {
                let like = |t: &Track| t.takes_notes() == from.takes_notes();
                let near = (next..self.tracks.len()).find(|&i| like(&self.tracks[i]));
                to = near.unwrap_or(to);
            }
            if to >= self.tracks.len() {
                ensure!(self.tracks.len() < MAX_TRACKS, "Track limit reached");
                let mut t = from.clone();
                let keep = std::mem::take(&mut t.lane.sound);
                let (chain, plugin) = (t.lane.chain.clone(), t.lane.plugin.clone());
                t.lane = Lane {
                    clips: vec![Clip::blank()],
                    slots: Some(vec![]),
                    automation: vec![],
                    pan_curve: vec![],
                    curves: vec![],
                    strands: Default::default(),
                    routing: Default::default(),
                    record: Default::default(),
                    folder: 0,
                    group: 0,
                    bus: false,
                    duck: false,
                    comp_group: 0,
                    solo: false,
                    mute: false,
                    ..t.lane
                };
                (t.lane.sound, t.lane.chain, t.lane.plugin) = (keep, chain, plugin);
                // Its routing starts over, and so does what its patch hears.
                t.lane.lanes_mut(&mut |l| {
                    l.modular.relisten(|_| 0);
                    if let Some(q) = &mut l.sequence {
                        q.fx.relisten(|_| 0);
                    }
                    l.routing.sends.clear();
                    l.modulation.repoint(|_| None, |_| None);
                });
                t.lane.rename_carried(|p| p.sends_to().is_none());
                self.tracks.push(t);
                to = self.tracks.len() - 1;
            }
            last = Some(to);
            for c in list {
                // Clips keep their kind, and one of either finds its place.
                let mut c = self.graft_with(to, from, c, &mut carry)?;
                c.start += at;
                let lane = &mut self.tracks[to].lane;
                lane.clips.retain(|c| !c.is_blank());
                lane.clips.push(c);
                out.push((to, lane.clips.len() - 1));
            }
        }
        if self.strands.follow || clips.along.iter().any(|b| b.insists()) {
            self.unpack_clips(&out, &clips.along)?;
        }
        self.lay_blocks(&clips.blocks, &out, at)?;
        self.settle_kinds();
        Ok(out)
    }

    /// Tracks by position, and folders with everything in them.
    pub fn lift_tracks(&self, tracks: &[usize], folders: &[u16]) -> Result<Tracks> {
        let inside = |id: u16| {
            let path = self.folder_path(id);
            path.iter().any(|x| folders.contains(x))
        };
        let folders: Vec<Folder> = self
            .folders
            .iter()
            .filter(|f| inside(f.id))
            .cloned()
            .collect();
        let taken = |(i, t): (usize, &Track)| {
            (tracks.contains(&i) || inside(t.lane.folder)).then(|| t.clone())
        };
        let tracks: Vec<Track> = self.tracks.iter().enumerate().filter_map(taken).collect();
        ensure!(
            !tracks.is_empty() || !folders.is_empty(),
            "Select a track first"
        );
        let is_own = |b: &&Bus| folders.iter().any(|f| f.bus == b.id);
        let buses = &self.routing.buses;
        let shelf = |b: &Bus| self.strands.of(b.id).clone();
        let mut out = Tracks {
            strangers: vec![],
            tracks,
            own: buses.iter().filter(is_own).cloned().collect(),
            shelves: buses.iter().filter(is_own).map(shelf).collect(),
            others: buses.iter().map(|b| (b.id, b.name.clone())).collect(),
            folders,
        };
        out.meet(self);
        Ok(out)
    }
    /// Put tracks at a place. In the project they are `home` to, they go on
    /// feeding the same buses. Elsewhere they look for buses of the same name:
    /// sends without one are left out, and outputs fall back to where the place
    /// leads. Returns the first new track and the names of lost sends.
    pub fn drop_tracks(
        &mut self,
        what: &Tracks,
        to: Place,
        home: bool,
    ) -> Result<(usize, Vec<String>)> {
        ensure!(
            self.tracks.len() + what.tracks.len() <= MAX_TRACKS,
            "Track limit reached"
        );
        ensure!(
            self.folders.len() + what.folders.len() <= MAX_FOLDERS,
            "Up to {MAX_FOLDERS} folders",
            MAX_FOLDERS);
        let at = to.index.min(self.tracks.len());
        let around = if self.folder(to.folder).is_some() {
            to.folder
        } else {
            0
        };
        self.keep_colors();
        for f in &mut self.folders {
            if f.at >= at && !what.tracks.is_empty() {
                f.at += what.tracks.len();
            }
        }
        // Buses: those that come along get new identities.
        let mut buses: Vec<(u16, u16)> = vec![];
        for b in &what.own {
            let id = self.routing.add(&b.name)?;
            *self.routing.buses.last_mut().unwrap() = Bus { id, ..b.clone() };
            buses.push((b.id, id));
        }
        for (old, name) in &what.others {
            if buses.iter().any(|b| b.0 == *old) {
                continue;
            }
            let own: Vec<u16> = buses.iter().map(|b| b.1).collect();
            let same = |b: &&Bus| {
                !own.contains(&b.id)
                    && if home {
                        b.id == *old
                    } else {
                        b.name.eq_ignore_ascii_case(name)
                    }
            };
            if let Some(b) = self.routing.buses.iter().find(same) {
                buses.push((*old, b.id));
            }
        }
        let bus = |id: u16| buses.iter().find(|b| b.0 == id).map(|b| b.1);
        // Folders, with the ones inside them.
        let mut folders: Vec<(u16, u16)> = vec![];
        for f in &what.folders {
            let id = (1..=u16::MAX)
                .find(|id| self.folder(*id).is_none())
                .unwrap_or(0);
            folders.push((f.id, id));
            let name = match home {
                true => copy_name(&f.name, |n| self.folders.iter().any(|x| x.name == n)),
                false => f.name.clone(),
            };
            let bus = bus(f.bus).unwrap_or(0);
            // A copy beside the original has a name of its own, and its bus the
            // same one, or nobody could tell the two buses apart.
            if let (true, Some(i)) = (home, self.routing.index(bus)) {
                self.routing.buses[i].name = name.clone();
            }
            self.folders.push(Folder {
                id,
                name,
                bus,
                at,
                ..f.clone()
            });
        }
        let folder = |id: u16| {
            let known = folders.iter().find(|f| f.0 == id);
            known.map_or(around, |f| f.1)
        };
        for (_, id) in &folders {
            let f = self.folder_mut(*id).unwrap();
            f.parent = folder(f.parent);
        }
        let mut lost: Vec<String> = vec![];
        let mut absent = vec![];
        let mut lose = |id: u16| {
            let name = what.others.iter().find(|b| b.0 == id);
            let name = name.map_or(say("a bus").to_string(), |b| b.1.clone());
            let name = told!("the send to {name}", name);
            if !lost.contains(&name) {
                lost.push(name);
            }
        };
        for (shelf, new) in what.shelves.iter().zip(&buses) {
            let mut shelf = shelf.clone();
            shelf.rename(|p| follow_bus(p, bus));
            self.with_shelf(Owner::Bus(new.1), |l| *l = shelf);
        }
        // Where things lead that fed something which did not come along.
        let outer = self.folder_output(around);
        for (old, new) in what.own.iter().zip(&buses) {
            let i = self.routing.index(new.1).unwrap();
            let b = &mut self.routing.buses[i];
            let old_top = what
                .folders
                .iter()
                .any(|f| f.bus == old.id && !folders.iter().any(|x| x.0 == f.parent));
            b.output = match b.output {
                // An outermost folder follows its new surroundings.
                Output::Bus(x) if old_top => bus(x)
                    .filter(|_| home && around == 0)
                    .map_or(outer, Output::Bus),
                Output::Bus(x) => bus(x).map_or(outer, Output::Bus),
                Output::Master if old_top => outer,
                o => o,
            };
            b.sends.retain_mut(|s| match bus(s.bus) {
                Some(x) => {
                    s.bus = x;
                    true
                }
                None => {
                    lose(s.bus);
                    false
                }
            });
            if let Key::Bus(x) = b.dynamics.key {
                b.dynamics.key = bus(x).map_or(Key::None, Key::Bus);
            }
            for x in b.modulation.sends().filter(|x| bus(*x).is_none()) {
                lose(x);
            }
            b.curves.retain_mut(|c| follow_bus(&mut c.param, bus));
            let swept = launcher::sweeps::lists(&mut b.sweeps);
            swept.for_each(|all| all.retain_mut(|c| follow_bus(&mut c.param, bus)));
        }
        // Tracks that others listen to need an identity nobody has.
        let mut ids: Vec<(u16, u16)> = vec![];
        // The ones that stayed behind are looked for by name. They may be here
        // by name only as well.
        for (old, name) in what.strangers.iter().filter(|_| !home) {
            let mut all = self.tracks.iter();
            let same = all.position(|t| t.lane.name.eq_ignore_ascii_case(name));
            let by_name = self.outside.iter().find(|x| x.1 == *name);
            match (same, by_name) {
                (Some(i), _) => {
                    if let Key::Track(new) = routing::track_key(self, i)? {
                        ids.push((*old, new));
                    }
                }
                (_, Some((new, _))) => ids.push((*old, *new)),
                _ => absent.push(told!("the source {name}", name)),
            }
        }
        // Whatever was taken for one of them is taken for the next one.
        let mut from = 1;
        for t in &what.tracks {
            let old = t.lane.routing.id;
            if old != 0 {
                let taken = |id: u16| {
                    self.tracks.iter().any(|t| {
                        t.lane.routing.id == id || t.lane.routing.dynamics.key == Key::Track(id)
                    }) || modulation::listened(self, id)
                        || self
                            .routing
                            .buses
                            .iter()
                            .any(|b| b.dynamics.key == Key::Track(id))
                        || ids.iter().any(|x| x.1 == id)
                        || self.outside.iter().any(|x| x.0 == id)
                        || self.is_heard(id)
                };
                let new = (from..=u16::MAX).find(|id| !taken(*id)).unwrap_or(0);
                from = new.max(from);
                ids.push((old, new));
            }
        }
        let track = |id: u16| ids.iter().find(|x| x.0 == id).map(|x| x.1);
        // What followers listen to, which may be here already.
        let heard = |id: u16| track(id).or(home.then_some(id));
        for (_, id) in &buses[..what.own.len()] {
            let i = self.routing.index(*id).unwrap();
            self.routing.buses[i].modulation.repoint(bus, heard);
            if let Key::Track(x) = self.routing.buses[i].dynamics.key {
                let new = heard(x).map_or(Key::None, Key::Track);
                self.routing.buses[i].dynamics.key = new;
            }
            super::hosted::Renamed {
                track: &track,
                bus: &bus,
                home,
            }
            .bus(&mut self.routing.buses[i]);
        }
        for (_, new) in &folders {
            let book = &mut self.folder_mut(*new).unwrap().remotes;
            book.repoint(&track, &bus);
        }
        let mut fresh = vec![];
        let names = self.tracks.iter().map(|t| t.lane.name.as_str());
        let names: std::collections::HashSet<&str> = names.collect();
        for t in &what.tracks {
            let mut t = t.clone();
            let l = &mut t.lane;
            let old_folder = l.folder;
            l.folder = folder(l.folder);
            let inside = folders.iter().any(|f| f.0 == old_folder);
            if home {
                l.name = copy_name(&l.name, |n| names.contains(n));
            }
            let r = &mut l.routing;
            r.id = track(r.id).unwrap_or(0);
            r.output = match r.output {
                Output::Bus(x) => match bus(x) {
                    Some(b) if inside || old_folder == 0 || !home => Output::Bus(b),
                    // It fed the folder that it leaves.
                    _ => outer,
                },
                Output::Master if !inside => outer,
                o => o,
            };
            r.dynamics.key = match r.dynamics.key {
                Key::Bus(x) => bus(x).map_or(Key::None, Key::Bus),
                Key::Track(x) => match track(x) {
                    Some(new) => Key::Track(new),
                    None if home => Key::Track(x),
                    None => Key::None,
                },
                Key::None | Key::Input(_) | Key::Own => Key::None,
            };
            takes::relisten(&mut l.record, |x| track(x).or(home.then_some(x)), bus);
            // So do plug-ins, and some tracks carry the output of others.
            super::hosted::Renamed {
                track: &track,
                bus: &bus,
                home,
            }
            .lane(l);
            // Patches and note effects listen to tracks, too.
            let there = |x| track(x).unwrap_or(if home { x } else { 0 });
            l.curves.retain_mut(|c| follow_bus(&mut c.param, bus));
            let swept = launcher::sweeps::lists(&mut l.sweeps);
            swept.for_each(|all| all.retain_mut(|c| follow_bus(&mut c.param, bus)));
            l.strands.rename(|p| follow_bus(p, bus));
            l.rename_carried(|p| follow_bus(p, bus));
            l.lanes_mut(&mut |l| {
                // Layers of an instrument have sends as well. Several old buses
                // may have led to one of the same name.
                let mut seen = vec![];
                l.routing.sends.retain_mut(|s| match bus(s.bus) {
                    Some(x) => {
                        s.bus = x;
                        !seen.contains(&x) && {
                            seen.push(x);
                            true
                        }
                    }
                    None => {
                        lose(s.bus);
                        false
                    }
                });
                l.modular.relisten(there);
                if let Some(q) = &mut l.sequence {
                    q.fx.relisten(there);
                }
                for x in l.modulation.sends().filter(|x| bus(*x).is_none()) {
                    lose(x);
                }
                l.modulation.repoint(bus, heard);
            });
            fresh.push(t);
        }
        lost.append(&mut absent);
        let count = fresh.len();
        self.tracks.splice(at..at, fresh);
        self.settle_folders();
        if !home && !what.strangers.is_empty() {
            // What is called the same here may hear these tracks in turn.
            for i in at..at + count {
                let names = self.unring(Owner::Track(i));
                let names = names.into_iter();
                lost.extend(names.map(|n| told!("the source {n}, which would feed back", n)));
            }
        }
        routing::check(self)?;
        Ok((at, lost))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        audio::{
            self,
            automation::{self as auto, Owner, Point, Shape},
        },
        session::sequence::{sequence_track, Note, Sequence, STEP},
    };

    fn tone(name: &str, hz: f32) -> Track {
        let mut t = create(name.into(), |w| {
            for k in 0..48_000 {
                let x = (k as f32 * hz / 48_000. * std::f32::consts::TAU).sin() * 0.2;
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })
        .unwrap();
        t.lane.name = name.into();
        t
    }
    fn keys() -> Track {
        let mut seq = Sequence::new(120, 1);
        for (k, key) in [60, 64, 67].into_iter().enumerate() {
            seq.notes.push(Note {
                expression: Default::default(),
                ops: Default::default(),
                tick: k as u32 * STEP * 4,
                key,
                len: STEP * 2,
                velocity: 100,
            });
        }
        sequence_track("Keys".into(), seq, Voice::Saw, 0, &[]).unwrap()
    }
    fn wave(s: &Session) -> Vec<f32> {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.wav");
        audio::export(s, &p).unwrap();
        let mut r = WavReader::open(p).unwrap();
        r.samples::<f32>().map(|x| x.unwrap()).collect()
    }
    fn near(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        let worst = a.iter().zip(b).map(|(a, b)| (a - b).abs());
        let worst = worst.fold(0f32, f32::max);
        let at = a.iter().zip(b).position(|(a, b)| (a - b).abs() > 1e-4);
        assert!(worst < 1e-4, "differs by {worst} from {at:?}");
    }

    #[test]
    fn tracks_sound_the_same_in_another_project() -> Result<()> {
        let mut a = Session {
            tracks: vec![tone("Lead", 440.), keys(), tone("Low", 110.)],
            ..Session::default()
        };
        let verb = a.routing.add("Echo")?;
        a.routing.buses[0].effects = audio::sound::Patch::default();
        let gone = a.routing.add("Rare")?;
        for bus in [verb, gone] {
            a.tracks[0].lane.routing.sends.push(routing::Send {
                bus,
                level: 0.5,
                pre: false,
            });
        }
        let mut filter = Device::new(Fx::Filter);
        filter.amount = 900.;
        a.tracks[0].lane.chain.push(filter);
        let line = vec![
            Point::new(0, 0.1, Shape::Linear),
            Point::new(40_000, 0.6, Shape::Hold),
        ];
        auto::store(&mut a, Owner::Track(0), &Param::Gain, line.clone())?;
        auto::store(&mut a, Owner::Track(0), &Param::Send(verb), line)?;
        a.fold_tracks(&[0, 1], "Synths")?;
        let f = a.folders[0].id;
        a.folder_mut(f).unwrap().look.color = 4;
        let lifted = a.lift_tracks(&[], &[f])?;
        assert_eq!(lifted.tracks.len(), 2);

        // The other project has an echo of its own, under another number.
        let mut b = Session::default();
        b.tracks.push(tone("Own", 80.));
        b.tracks[0].lane.mute = true;
        b.routing.add("Something")?;
        b.routing.add("echo")?;
        let place = Place {
            folder: 0,
            index: 1,
        };
        let (at, lost) = b.drop_tracks(&lifted, place, false)?;
        assert_eq!((at, lost), (1, vec!["the send to Rare".to_string()]));
        assert_eq!(b.folders[0].name, "Synths");
        assert_eq!(b.folders[0].look.color, 4);
        assert_eq!(b.tracks[1].lane.name, "Lead");
        let sends = &b.tracks[1].lane.routing.sends;
        assert_eq!((sends.len(), sends[0].bus), (1, 2));
        assert!(b.tracks[1]
            .lane
            .curves
            .iter()
            .any(|c| c.param == Param::Send(2)));
        assert_eq!(
            b.tracks[1].lane.routing.output,
            b.folder_output(b.folders[0].id)
        );
        // Heard alone, both say the same.
        a.tracks[2].lane.mute = true;
        a.tracks[0].lane.routing.sends.pop();
        near(&wave(&b), &wave(&a));
        // Its audio is in the file of the other project.
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("b.tcs");
        b.save(&path, false)?;
        drop((a, lifted));
        near(&wave(&Session::open(&path)?), &wave(&b));
        Ok(())
    }
    #[test]
    fn a_copy_at_home_keeps_its_routing() -> Result<()> {
        let mut s = Session {
            tracks: vec![tone("A", 200.), tone("B", 300.)],
            ..Session::default()
        };
        let bus = s.routing.add("Return")?;
        s.tracks[1].lane.routing.sends.push(routing::Send {
            bus,
            level: 1.,
            pre: true,
        });
        let Key::Track(id) = routing::track_key(&mut s, 0)? else {
            panic!()
        };
        s.tracks[1].lane.routing.dynamics.key = Key::Track(id);
        let lifted = s.lift_tracks(&[1], &[])?;
        let place = Place {
            folder: 0,
            index: 2,
        };
        let (at, lost) = s.drop_tracks(&lifted, place, true)?;
        assert!(at == 2 && lost.is_empty());
        assert_eq!(s.tracks[2].lane.name, "B 2");
        let r = &s.tracks[2].lane.routing;
        assert_eq!((r.dynamics.key, r.sends[0].bus), (Key::Track(id), bus));
        // Elsewhere there is nothing to listen to.
        let mut t = Session::default();
        t.drop_tracks(&lifted, place, false)?;
        assert_eq!(t.tracks[0].lane.routing.dynamics.key, Key::None);
        // Both together keep listening to each other.
        let both = s.lift_tracks(&[0, 1], &[])?;
        t.drop_tracks(&both, place, false)?;
        let key = t.tracks[2].lane.routing.dynamics.key;
        assert_eq!(key, Key::Track(t.tracks[1].lane.routing.id));
        Ok(())
    }
    #[test]
    fn a_folder_pasted_beside_itself_names_its_bus_like_itself() -> Result<()> {
        let mut s = Session {
            tracks: vec![tone("A", 200.), tone("B", 300.)],
            ..Session::default()
        };
        let id = s.fold_tracks(&[0], "Drums")?.0;
        let lifted = s.lift_tracks(&[], &[id])?;
        let index = s.tracks.len();
        let (at, _) = s.drop_tracks(&lifted, Place { folder: 0, index }, true)?;
        let f = s.folder(s.tracks[at].lane.folder).unwrap();
        let bus = s.routing.bus(f.bus).unwrap();
        assert_eq!((&*f.name, &*bus.name), ("Drums 2", "Drums 2"));
        let before = s.routing.bus(s.folder(id).unwrap().bus).unwrap();
        assert_eq!(before.name, "Drums", "the original keeps its name");
        Ok(())
    }
    #[test]
    fn clips_bring_audio_and_notes_along() -> Result<()> {
        let mut a = Session {
            tracks: vec![tone("Lead", 440.), keys()],
            ..Session::default()
        };
        a.tracks[0].lane.clips = vec![
            Clip {
                start: 10_000,
                offset: 5_000,
                len: 10_000,
                ..Clip::default()
            },
            Clip {
                start: 30_000,
                offset: 0,
                len: 8_000,
                ..Clip::default()
            },
        ];
        let line = vec![
            Point::new(5_000, 0.2, Shape::Linear),
            Point::new(15_000, 0.8, Shape::Linear),
        ];
        a.tracks[0].lane.clips[0].curves.push(auto::Curve {
            param: Param::Gain,
            label: "Gain".into(),
            points: line,
        });
        a.tracks[1].lane.clips[0].start = 10_000;
        let lifted = a.lift_clips(&[(0, 0), (0, 1), (1, 0)])?;
        assert_eq!(
            (lifted.lanes.len(), lifted.lanes[0].2[1].start),
            (2, 20_000)
        );

        // Onto audio tracks. What each clip holds goes along with it.
        let mut b = Session {
            tracks: vec![tone("Own", 80.), tone("Other", 90.)],
            ..Session::default()
        };
        b.delete_clips(&[(0, 0), (1, 0)])?;
        let at = b.drop_clips(&lifted, 10_000, 0)?;
        assert_eq!(at, [(0, 0), (0, 1), (1, 0)]);
        assert_eq!(b.tracks.len(), 2);
        assert!(b.tracks[1].lane.keys(&b.tracks[1].lane.clips[0]));
        // Nothing plays them there until the track has an instrument.
        assert!(b.tracks[1].lane.mute_keys() && !b.tracks[0].takes_notes());
        b.tracks[1].lane.rest.instrument = false;
        let seq = b.tracks[1].sequence()?;
        b.resequence(1, seq, Voice::Saw, 0)?;
        let (x, y) = (wave(&b), wave(&a));
        near(&x, &y);
        let c = &b.tracks[0].lane.clips[0];
        assert_eq!(c.curves[0].points[0].at, c.offset);
        // Onto a track of notes the audio goes beside those, and the notes, which
        // come from the track below, onto a new one.
        let mut c = Session {
            tracks: vec![keys()],
            ..Session::default()
        };
        let at = c.drop_clips(&lifted, 200_000, 0)?;
        assert_eq!(at, [(0, 1), (0, 2), (1, 0)]);
        assert!(c.tracks[0].lane.mixed() && c.tracks[1].tape.is_none());
        let at = c.drop_clips(&a.lift_clips(&[(1, 0)])?, 300_000, 0)?;
        assert_eq!(at, [(0, 3)]);
        assert!(c.tracks[0].lane.keys(&c.tracks[0].lane.clips[3]));
        Ok(())
    }
}
