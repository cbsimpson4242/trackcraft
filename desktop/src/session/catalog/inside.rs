// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in a project that is not open, and bringing parts of it into
//! another one. The list is made from what stands before the audio. To bring
//! something the file is opened like any other, and it is never written.
//!
//! Audio comes along like everything else in memory: the next save of the
//! project it was brought into writes it there.
use super::*;
use crate::session::{
    folders::{copy_name, Place, Row},
    launcher::Scene,
    preset::content::{ClipSound, Spot},
    preset::rack::Done,
    transfer::Tracks,
};

/// Something in a project, by its place there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Track(usize),
    Folder(u16),
    Bus(u16),
    Scene(usize),
    /// A clip of a track in the arrangement, and one in the launcher.
    Clip(usize, usize),
    Slot(usize, usize),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub part: Part,
    pub name: String,
    pub sort: Sort,
    /// Folders around it.
    pub depth: usize,
    /// Its chosen colour and its place, as the arrangement takes them.
    pub color: (u8, usize),
    pub from: u64,
    pub len: u64,
    /// How much comes along, in a few words.
    pub about: String,
    /// Bytes of audio that stand in the file for it, and hosted devices.
    pub audio: u64,
    pub plugins: usize,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub glance: Glance,
    pub stamp: Stamp,
    /// Tracks in their folders from top to bottom, then buses, scenes, clips.
    pub entries: Vec<Entry>,
}

pub fn contents(path: &Path) -> Result<Contents> {
    let (m, _) = manifest(path)?;
    let stamp = stamp(&std::fs::metadata(path)?);
    let glance = Glance::of(&m);
    // The program's own order of rows needs a project, though not its audio.
    let mut frame = Session {
        folders: m.folders.clone(),
        routing: m.routing.clone(),
        launcher: m.launcher.clone(),
        ..Session::default()
    };
    let blank = import_rest()?;
    let mut sizes = vec![];
    for (lane, bytes) in m.tracks {
        let mut t = blank.clone();
        t.lane = lane;
        frame.tracks.push(t);
        sizes.push(bytes);
    }
    let mut out = Contents {
        glance,
        stamp,
        entries: vec![],
    };
    frame.list_rows(&sizes, &mut out.entries);
    frame.list_rest(&sizes, &mut out.entries);
    Ok(out)
}
fn some(n: usize, one: &str) -> Option<String> {
    match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        n => Some(format!("{n} {one}s")),
    }
}
fn told(all: impl IntoIterator<Item = Option<String>>) -> String {
    let all: Vec<String> = all.into_iter().flatten().collect();
    all.join("  •  ")
}
impl Session {
    fn sort_of(lane: &Lane) -> Sort {
        let notes = !lane.has_appended_audio
            && lane.effect_print.is_none()
            && (lane.sequence.is_some() || !lane.notes.is_empty());
        if notes {
            Sort::Notes
        } else {
            Sort::Audio
        }
    }
    fn hosted_on(lane: &Lane) -> usize {
        let mut lane = lane.clone();
        let mut n = 0;
        lane.hosted_mut(&mut |_| n += 1);
        n
    }
    fn list_rows(&self, sizes: &[u64], out: &mut Vec<Entry>) {
        for line in self.outline(true) {
            let entry = match line.row {
                Row::Folder(k) => {
                    let f = &self.folders[k];
                    let inside = self.folder_tracks(f.id);
                    Entry {
                        part: Part::Folder(f.id),
                        name: f.name.clone(),
                        sort: Sort::Folder,
                        depth: self.folder_path(f.parent).len(),
                        color: (f.look.color, k),
                        from: 0,
                        len: 0,
                        about: told([some(inside.len(), "track")]),
                        audio: sizes[inside.clone()].iter().sum(),
                        plugins: self.tracks[inside]
                            .iter()
                            .map(|t| Self::hosted_on(&t.lane))
                            .sum(),
                    }
                }
                Row::Track(i) => {
                    let l = &self.tracks[i].lane;
                    let clips = l.clips.iter().filter(|c| !c.is_blank()).count();
                    let slots = l.slots.iter().flatten().flatten().count() + l.swept().count();
                    let first = l.clips.iter().filter(|c| !c.is_blank());
                    let from = first.clone().map(|c| c.start).min().unwrap_or(0);
                    let end = first.map(|c| c.start.saturating_add(c.len)).max();
                    Entry {
                        part: Part::Track(i),
                        name: l.name.clone(),
                        sort: Self::sort_of(l),
                        depth: self.folder_path(l.folder).len(),
                        color: (l.look.color, i),
                        from,
                        len: end.unwrap_or(0).saturating_sub(from),
                        about: told([
                            some(clips, "clip"),
                            some(slots, "slot"),
                            some(l.chain.len() + l.sound.modules.len(), "device"),
                            some(Self::hosted_on(l), "plug-in"),
                        ]),
                        audio: sizes[i],
                        plugins: Self::hosted_on(l),
                    }
                }
            };
            out.push(entry);
        }
    }
    fn list_rest(&self, sizes: &[u64], out: &mut Vec<Entry>) {
        let owned = |id: u16| self.folders.iter().any(|f| f.bus == id);
        for (k, b) in self.routing.buses.iter().enumerate() {
            if owned(b.id) {
                continue;
            }
            out.push(Entry {
                part: Part::Bus(b.id),
                name: b.name.clone(),
                sort: Sort::Bus,
                depth: 0,
                color: (0, k),
                from: 0,
                len: 0,
                about: told([some(b.effects.modules.len(), "device")]),
                audio: 0,
                plugins: 0,
            });
        }
        for j in 0..self.scene_count() {
            let filled = |t: &&Track| t.lane.slot(j).is_some();
            let swept = self.rails().filter(|r| self.sweep(*r, j).is_some());
            let count = self.tracks.iter().filter(filled).count() + swept.count();
            if count == 0 {
                continue;
            }
            let scene = self.scene(j);
            out.push(Entry {
                part: Part::Scene(j),
                name: match scene.name.is_empty() {
                    true => format!("Scene {}", j + 1),
                    false => scene.name,
                },
                sort: Sort::Folder,
                depth: 0,
                color: (scene.color, j),
                from: 0,
                len: 0,
                about: told([some(count, "clip")]),
                audio: 0,
                plugins: 0,
            });
        }
        for (i, t) in self.tracks.iter().enumerate() {
            let l = &t.lane;
            let mut add = |part, c: &Clip, place: String| {
                let cue = c.cue();
                out.push(Entry {
                    part,
                    name: match cue.name.is_empty() {
                        true => l.name.clone(),
                        false => cue.name.clone(),
                    },
                    sort: Self::sort_of(l),
                    depth: 0,
                    color: match cue.color {
                        0 => (l.look.color, i),
                        n => (n, i),
                    },
                    from: c.start,
                    len: c.len,
                    about: format!("{}  •  {place}", l.name),
                    audio: sizes[i],
                    plugins: Self::hosted_on(l),
                });
            };
            for (j, c) in l.clips.iter().enumerate().filter(|c| !c.1.is_blank()) {
                let s = c.start / RATE as u64;
                add(Part::Clip(i, j), c, format!("at {}:{:02}", s / 60, s % 60));
            }
            let slots = l.slots.iter().flatten().enumerate();
            for (j, c) in slots.filter_map(|(j, c)| Some((j, c.as_ref()?))) {
                add(Part::Slot(i, j), c, format!("in scene {}", j + 1));
            }
        }
    }
}

// --------------------------------------------------------------- bringing

/// Where things go: whole tracks among the others, clips at a frame of the
/// song or into a slot, and scenes before one that is there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub place: Place,
    pub at: u64,
    /// The track that a clip goes to, if it can play it.
    pub track: Option<usize>,
    pub slot: Option<usize>,
    pub scene: usize,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    pub tracks: Vec<usize>,
    pub folders: Vec<u16>,
    pub buses: Vec<u16>,
    pub scenes: Vec<usize>,
    pub clips: Vec<(usize, Option<usize>)>,
    /// Sends that were left out, and other things that found no place.
    pub lost: Vec<String>,
}

/// Parts by what they are, without tracks that a folder brings anyway.
struct Sorted {
    tracks: Vec<usize>,
    folders: Vec<u16>,
    buses: Vec<u16>,
    scenes: Vec<usize>,
    clips: Vec<(usize, Clip)>,
}
impl Session {
    fn sorted(&self, parts: &[Part]) -> Result<Sorted> {
        let gone = "This is no longer in the project";
        let mut s = Sorted {
            tracks: vec![],
            folders: vec![],
            buses: vec![],
            scenes: vec![],
            clips: vec![],
        };
        for p in parts {
            match *p {
                Part::Track(i) => {
                    ensure!(i < self.tracks.len(), gone);
                    s.tracks.push(i);
                }
                Part::Folder(id) => {
                    self.folder(id).context(gone)?;
                    s.folders.push(id);
                }
                Part::Bus(id) => {
                    self.routing.bus(id).context(gone)?;
                    s.buses.push(id);
                }
                Part::Scene(j) => {
                    ensure!(j < self.scene_count(), gone);
                    s.scenes.push(j);
                }
                Part::Clip(i, j) => {
                    let c = self.tracks.get(i).and_then(|t| t.lane.clips.get(j));
                    s.clips.push((i, c.context(gone)?.clone()));
                }
                Part::Slot(i, j) => {
                    let c = self.tracks.get(i).and_then(|t| t.lane.slot(j));
                    s.clips.push((i, c.context(gone)?.clone()));
                }
            }
        }
        Ok(s)
    }
    /// Tracks that scenes need and that `to` has none like, in their order.
    fn cast(&self, scenes: &[usize], to: &Session) -> Vec<usize> {
        let all = 0..self.tracks.len();
        let plays = |i: &usize| {
            scenes
                .iter()
                .any(|j| self.tracks[*i].lane.slot(*j).is_some())
        };
        let new = |i: &usize| to.like(&self.tracks[*i]).is_none();
        all.filter(plays).filter(new).collect()
    }
    /// A track that is called and sounds like one of another project.
    fn like(&self, t: &Track) -> Option<usize> {
        let voice = voice_of(t);
        let mut all = self.tracks.iter();
        all.position(|x| x.lane.name == t.lane.name && voice_of(x) == voice)
    }
    fn parcel(&self, s: &Sorted, to: &Session, along: &[u16]) -> Result<Tracks> {
        let mut what = self.lift_with(&s.tracks, &s.folders, &s.buses)?;
        // Tracks for scenes come with their devices and nothing to play.
        for i in self.cast(&s.scenes, to) {
            let own = self.lift_tracks(&[i], &[])?;
            let mut t = own
                .tracks
                .into_iter()
                .next()
                .context("No track")?
                .emptied()?;
            t.lane.folder = 0;
            what.tracks.push(t);
        }
        what.along(self, along);
        Ok(what)
    }
    /// Buses that parts of this project feed or listen to, and that `to` has
    /// none of the same name for.
    pub fn bus_gaps(&self, parts: &[Part], to: &Session) -> Result<Vec<(u16, String)>> {
        let s = self.sorted(parts)?;
        Ok(self.parcel(&s, to, &[])?.missing(self, to))
    }
    /// Bring parts of another project here, with these buses of it as well.
    /// Whatever else they feed is found by its name, or left out.
    pub fn bring(
        &mut self,
        from: &Session,
        parts: &[Part],
        along: &[u16],
        to: Goal,
    ) -> Result<Brought> {
        let s = from.sorted(parts)?;
        ensure!(!parts.is_empty(), "Choose something to bring along first");
        let mut out = Brought::default();
        let whole = from.parcel(&s, self, along)?;
        if whole.counts() != (0, 0, 0) {
            let had = (self.folders.len(), self.routing.buses.len());
            let (at, lost) = self.drop_tracks(&whole, to.place, false)?;
            out.tracks = (at..at + whole.tracks.len()).collect();
            out.folders = self.folders[had.0..].iter().map(|f| f.id).collect();
            out.buses = self.routing.buses[had.1..].iter().map(|b| b.id).collect();
            out.lost = lost;
            // Two buses of one name could not be told apart by those to come.
            for id in out.buses.clone() {
                let k = self.routing.index(id).context("This bus is gone")?;
                let name = self.routing.buses[k].name.clone();
                let taken = |n: &str| {
                    let mut all = self.routing.buses.iter().filter(|b| b.id != id);
                    all.any(|b| b.name.eq_ignore_ascii_case(n))
                };
                if taken(&name) {
                    self.routing.buses[k].name = copy_name(&name, taken);
                }
            }
        }
        if !s.scenes.is_empty() {
            self.bring_scenes(from, &s.scenes, to.scene, &mut out)?;
        }
        let first = s.clips.iter().map(|c| c.1.start).min().unwrap_or(0);
        for (k, (i, c)) in s.clips.iter().enumerate() {
            let sound = ClipSound::of(from, *i, c)?;
            let spot = match (to.track, to.slot) {
                (Some(t), Some(slot)) => Spot::Slot(t, slot + k),
                // Several keep their distance.
                (t, _) => Spot::Song(t, to.at + (c.start - first)),
            };
            if let Spot::Slot(_, slot) = spot {
                while self.scene_count() <= slot {
                    self.insert_scene(self.scene_count())?;
                }
            }
            let (track, at, done) = self.put_clip(&sound, spot)?;
            if matches!(spot, Spot::Song(..)) && to.track != Some(track) {
                self.tracks[track].lane.name = from.tracks[*i].lane.name.clone();
            }
            let Done { lost, .. } = done;
            out.lost.extend(lost);
            out.clips.push((track, at));
        }
        out.lost.sort();
        out.lost.dedup();
        crate::audio::routing::check(self)?;
        self.check_whole()?;
        Ok(out)
    }
    fn bring_scenes(
        &mut self,
        from: &Session,
        scenes: &[usize],
        to: usize,
        out: &mut Brought,
    ) -> Result<()> {
        for (n, j) in scenes.iter().enumerate() {
            let at = (to + n).min(self.scene_count());
            self.insert_scene(at)?;
            let scene: Scene = from.scene(*j);
            self.scenes_mut()[at] = scene;
            for t in &from.tracks {
                let Some(c) = t.lane.slot(*j) else {
                    continue;
                };
                let track = self
                    .like(t)
                    .with_context(|| format!("{} found no track to play it", t.lane.name))?;
                self.bring_slot(t, c, track, at, false)?;
            }
            out.scenes.push(at);
        }
        Ok(())
    }
}
/// What makes the sound of a track, without what it plays and how it is mixed.
fn voice_of(t: &Track) -> String {
    let l = Lane {
        clips: vec![],
        slots: None,
        notes: vec![],
        automation: vec![],
        pan_curve: vec![],
        curves: vec![],
        strands: Default::default(),
        look: Default::default(),
        record: Default::default(),
        rest: Default::default(),
        comment: String::new(),
        stem: None,
        routing: Default::default(),
        feed: None,
        // More audio may lie behind the first, and a print of old effects.
        has_appended_audio: false,
        effect_print: None,
        folder: 0,
        group: 0,
        comp_group: 0,
        volume: 1.,
        pan: 0.,
        mute: false,
        solo: false,
        sequence: t.lane.sequence.clone().map(|mut q| {
            (q.bars, q.notes) = (1, vec![]);
            q.phrases.clear();
            q
        }),
        ..t.lane.clone()
    };
    serde_json::to_string(&l).unwrap_or_default()
}
