// SPDX-License-Identifier: GPL-3.0-or-later
use crate::lang::own;
use super::*;
use crate::session::{
    elastic::Warp,
    expression::{Lane as Move, LIFE},
    folders::{Line, Row},
    interchange::hue_rgb,
    stretch::{Mode, Progress},
};

#[path = "write_events.rs"]
mod events;

/// Notes written in full with every clip, up to this many in one project.
/// Beyond that, clips only get what they play.
const MAX_WRITTEN: usize = 300_000;

enum Item {
    /// All of a track's or sample's audio, or a part of it.
    Audio(Arc<Media>, u64, u64),
    Bytes(Vec<u8>),
}
/// An expression's name and unit, and its values over time.
type Expression = (&'static str, &'static str, Vec<(f64, f64)>);
/// Names given to the parts of one track or bus.
#[derive(Default)]
struct Names {
    track: String,
    channel: String,
    params: Vec<(Param, String)>,
}
impl Names {
    fn param(&self, p: &Param) -> Option<&str> {
        self.params.iter().find(|x| x.0 == *p).map(|x| x.1.as_str())
    }
}
/// What a track is made of in the file.
#[derive(Clone, Copy, PartialEq)]
enum Node {
    Track(usize),
    /// By position, with the bus that belongs to it.
    Folder(usize, Option<usize>),
    /// A bus without a folder. It stands on its own, and what feeds it says so.
    Bus(usize),
    /// One of the older numbered groups.
    Group(u16),
}

/// The rate and the length of the file for a part of some audio. Where the
/// project has the very frames of a recording at its own rate, those go out, and
/// otherwise the ones that it keeps.
fn form(s: &Session, m: &Media, (from, len): (u64, u64)) -> (Rate, u64) {
    let whole = (from, len) == (0, m.frames);
    let own = m.original_at(s.chosen).filter(|_| whole);
    own.map_or((Rate::FILE, len), |n| (s.chosen, n))
}

struct Export<'a> {
    s: &'a Session,
    clock: Clock,
    xml: Writer,
    next: usize,
    files: Vec<(String, Item)>,
    /// Where the audio of each track went.
    media: Vec<Option<String>>,
    tracks: Vec<Names>,
    buses: Vec<Names>,
    /// Those of folders without a bus. The others go by that of their bus.
    folders: Vec<Names>,
    groups: Vec<(u16, Names)>,
    /// Gain and pan curves that stand on the fader.
    on_fader: Vec<(bool, bool)>,
    whole: bool,
    exact: Exact,
    report: &'a mut Report,
}

/// Write a project for other programs. An existing file is kept.
pub fn write(
    s: &Session,
    title: &str,
    path: &Path,
    progress: &Progress,
    report: &mut Report,
) -> Result<()> {
    ensure!(!s.tracks.is_empty(), "Add a track before exporting");
    // The file is for others, so it does not say whose folder a plug-in is in.
    let mut plain = plainly(s, report);
    plain.hosted_mut(&mut |p| p.relocate(short(p.path()).into()));
    let s = &plain;
    let mut e = Export::new(s, report);
    let project = e.project()?;
    let mut meta = Writer::new();
    let info = &s.info;
    e.exact.title = title.into();
    meta.start("MetaData")
        .text("Title", song_title(info, title));
    if !info.author.is_empty() {
        meta.text("Artist", &info.author);
    }
    for (name, text) in [("Album", &info.album), ("Year", &info.year)] {
        if !text.is_empty() {
            meta.text(name, text);
        }
    }
    if !info.comments.is_empty() {
        meta.text("Comment", &info.comments);
    }
    let files = e.files;
    let exact = serde_json::to_vec(&e.exact)?;
    let size = |i: &Item| match i {
        Item::Audio(m, from, len) => form(s, m, (*from, *len)).1 * 8,
        Item::Bytes(b) => b.len() as u64,
    };
    progress.begin(files.iter().map(|f| size(&f.1)).sum());
    atomic_file(path, false, |out| {
        let mut zip = Zip::new(BufWriter::with_capacity(1 << 18, out));
        zip.text("project.xml", project.as_bytes())?;
        zip.text("metadata.xml", meta.finish().as_bytes())?;
        zip.text(EXTRA, &exact)?;
        for (name, item) in &files {
            match item {
                Item::Bytes(b) => {
                    zip.text(name, b)?;
                    progress.step(b.len() as u64)?;
                }
                Item::Audio(m, from, len) => {
                    // Only what is whole has another rate, and begins at zero.
                    let (rate, len) = form(s, m, (*from, *len));
                    let head = wave::head_at(rate, len)?;
                    zip.stored(name, head.len() as u64 + len * 8, |put| {
                        put(&head)?;
                        super::super::frames_at(m, rate, (*from, len), progress, put)
                    })?;
                }
            }
        }
        zip.finish()?;
        Ok(())
    })?;
    report.sort();
    Ok(())
}

/// A project where every setting has one curve at most, as other programs know
/// them.
pub(in crate::session::interchange) fn plainly(s: &Session, report: &mut Report) -> Session {
    let landed = s.without_ranges();
    if landed.is_some() {
        report.rough("Points with a random range are written where they land on the first pass");
    }
    let s = landed.as_ref().unwrap_or(s);
    match s.flattened() {
        Some(s) => {
            report.rough("Automation clips, and automation that moves or scales a value, are written as the curve that they come to");
            s
        }
        None => s.clone(),
    }
}

/// The name of the piece, or else that of the project.
pub(super) fn song_title<'a>(info: &'a range::Info, title: &'a str) -> &'a str {
    match info.title.trim() {
        "" => title,
        own => own,
    }
}
fn color(rgb: u32) -> String {
    format!("#{rgb:06x}")
}
impl<'a> Export<'a> {
    fn new(s: &'a Session, report: &'a mut Report) -> Self {
        let count = |t: &Track| -> usize {
            if let Some(q) = t.lane.sequence.as_ref().filter(|_| t.lane.phrased()) {
                let phrase = |c: &Clip| q.phrase(c.notes.as_ref()?.phrase);
                let notes = |c| phrase(c).map_or(0, |p| q.notes_in(p).len());
                return t.lane.all_clips().map(notes).sum();
            }
            let clips = t.lane.clips.len() + t.lane.slots.iter().flatten().flatten().count();
            t.sequence().map_or(0, |q| q.notes.len() * clips)
        };
        Self {
            s,
            clock: Clock::of(s),
            xml: Writer::new(),
            next: 0,
            files: vec![],
            media: vec![None; s.tracks.len()],
            tracks: vec![],
            buses: vec![],
            folders: vec![],
            groups: vec![],
            on_fader: vec![],
            whole: s.tracks.iter().map(count).sum::<usize>() <= MAX_WRITTEN,
            exact: Exact::of(s),
            report,
        }
    }
    fn id(&mut self) -> String {
        self.next += 1;
        format!("id{}", self.next)
    }
    fn names(&mut self) -> Names {
        Names {
            track: self.id(),
            channel: self.id(),
            params: vec![],
        }
    }

    fn project(&mut self) -> Result<String> {
        let s = self.s;
        for t in &s.tracks {
            let l = &t.lane;
            let has = |p: &Param| {
                l.curves
                    .iter()
                    .any(|c| c.param == *p && !c.points.is_empty())
            };
            // A curve ahead of the devices has no name in the format. On an
            // unused fader it does the same for everyone.
            let loud = |v: f32| f64::from(v) * l.volume <= 2.;
            let gain = curve(l, &Param::Gain).is_some_and(|c| {
                !has(&Param::Volume) && l.volume > 0. && c.points.iter().all(|p| loud(p.value * 2.))
            });
            let pan = curve(l, &Param::Pan).is_some() && !has(&Param::Balance) && l.pan == 0.;
            self.on_fader.push((gain, pan));
        }
        for _ in &s.tracks {
            let n = self.names();
            self.tracks.push(n);
        }
        for _ in &s.routing.buses {
            let n = self.names();
            self.buses.push(n);
        }
        for _ in &s.folders {
            let n = self.names();
            self.folders.push(n);
        }
        for t in &s.tracks {
            let l = &t.lane;
            let used = l.bus && l.routing.output == Output::Master;
            if used && self.groups.iter().all(|g| g.0 != l.group) {
                let n = self.names();
                self.exact.groups.insert(n.track.clone(), l.group);
                self.groups.push((l.group, n));
            }
        }
        let names = self.tracks.iter().chain(&self.buses);
        self.exact.order = names.map(|n| n.track.clone()).collect();
        for (k, f) in s.folders.iter().enumerate() {
            let key = match self.folder(k) {
                Node::Folder(_, Some(b)) => self.buses[b].track.clone(),
                _ => self.folders[k].track.clone(),
            };
            self.exact.folders.push((key, f.clone()));
        }

        let (tempo, meter) = (self.id(), self.id());
        // A project in the older form says exactly what it always did.
        let classic = s.tempo.is_default() && (Bpm::whole(30)..=Bpm::whole(300)).contains(&s.bpm);
        self.xml.start("Project").attr("version", "1.0");
        self.xml
            .start("Application")
            .attr("name", "TrackCraft")
            .attr("version", env!("CARGO_PKG_VERSION"))
            .end();
        self.xml.start("Transport");
        self.xml
            .start("Tempo")
            .attr("id", &tempo)
            .attr("name", "Tempo")
            .attr("unit", "bpm")
            .attr("min", if classic { "30.0" } else { "20.0" })
            .attr("max", if classic { "300.0" } else { "666.0" })
            .number("value", s.bpm.f64())
            .end();
        self.xml
            .start("TimeSignature")
            .attr("id", &meter)
            .attr("numerator", s.meter)
            .attr("denominator", s.tempo.under)
            .end()
            .end();
        self.xml.start("Structure");
        // Tracks nest as they do in folders. Where they are heard is a matter
        // of each channel's destination.
        self.rows(&s.outline(true))?;
        for b in 0..s.routing.buses.len() {
            if self.folder_of(b).is_none() {
                self.strip(Node::Bus(b), &[])?;
            }
        }
        for g in 0..self.groups.len() {
            self.strip(Node::Group(self.groups[g].0), &[])?;
        }
        self.master();
        self.xml.end();
        self.arrangement(&tempo, &meter)?;
        self.scenes()?;
        let inside = s.tracks.iter().any(|t| t.lane.send > 0.);
        if inside {
            self.report
                .rough("The shared room is a TrackCraft device. Other programs leave it out");
        }
        Ok(std::mem::replace(&mut self.xml, Writer::new()).finish())
    }

    /// A folder with its bus. A bus belongs to the first folder that names it.
    fn folder(&self, k: usize) -> Node {
        let b = self.s.routing.index(self.s.folders[k].bus);
        Node::Folder(k, b.filter(|b| self.folder_of(*b) == Some(k)))
    }
    fn folder_of(&self, bus: usize) -> Option<usize> {
        let id = self.s.routing.buses[bus].id;
        self.s.folders.iter().position(|f| f.bus == id)
    }
    /// Tracks and folders, each with what lies in it.
    fn rows(&mut self, lines: &[Line]) -> Result<()> {
        let mut rest = lines;
        while let Some((line, below)) = rest.split_first() {
            let inner = below.iter().take_while(|l| l.depth > line.depth).count();
            let (inside, after) = below.split_at(inner);
            let n = match line.row {
                Row::Track(i) => Node::Track(i),
                Row::Folder(k) => self.folder(k),
            };
            self.strip(n, inside)?;
            rest = after;
        }
        Ok(())
    }

    /// `inside` are the rows of a folder.
    fn strip(&mut self, n: Node, inside: &[Line]) -> Result<()> {
        let s = self.s;
        let names = match n {
            Node::Track(i) => Some(&self.tracks[i]),
            Node::Bus(i) | Node::Folder(_, Some(i)) => Some(&self.buses[i]),
            Node::Folder(k, None) => Some(&self.folders[k]),
            Node::Group(g) => self.groups.iter().find(|x| x.0 == g).map(|x| &x.1),
        };
        let (track, channel) =
            names.map_or(Default::default(), |n| (n.track.clone(), n.channel.clone()));
        let (name, hue, kind, role) = match n {
            Node::Track(i) => {
                let t = &s.tracks[i];
                let kind = match (t.sequence().is_ok(), t.tape.is_some()) {
                    (true, true) => "notes audio",
                    (true, false) => "notes",
                    _ => "audio",
                };
                let l = &s.tracks[i].lane;
                let hue = hue_rgb(l.look.color, i);
                (l.name.clone(), Some(hue), kind, "regular")
            }
            Node::Folder(k, _) => {
                let f = &s.folders[k];
                let hue = (f.look.color > 0).then(|| hue_rgb(f.look.color, 0));
                (f.name.clone(), hue, "tracks", "submix")
            }
            Node::Bus(i) => {
                let b = &s.routing.buses[i];
                let here = Output::Bus(b.id);
                let fed = s.tracks.iter().any(|t| t.lane.routing.output == here)
                    || s.routing.buses.iter().any(|b| b.output == here);
                let role = if fed { "submix" } else { "effect" };
                (b.name.clone(), None, "audio", role)
            }
            Node::Group(g) => (told!("Group {g}", g), None, "audio", "submix"),
        };
        // Folders say something about themselves through their bus.
        let (off, comment) = match n {
            Node::Track(i) => (s.tracks[i].lane.rest.track, &*s.tracks[i].lane.comment),
            Node::Bus(i) | Node::Folder(_, Some(i)) => {
                (s.routing.buses[i].off, &*s.routing.buses[i].comment)
            }
            _ => (false, ""),
        };
        self.xml
            .start("Track")
            .attr("id", &track)
            .attr("name", &name)
            .attr("contentType", kind)
            .attr("loaded", !off);
        if !comment.is_empty() {
            self.xml.attr("comment", comment);
        }
        if let Some(hue) = hue {
            self.xml.attr("color", color(hue));
        }
        if let Node::Folder(_, None) = n {
            // Nothing is heard through it, so it has no channel.
            self.rows(inside)?;
            self.xml.end();
            return Ok(());
        }
        let output = match n {
            Node::Track(i) => s.tracks[i].lane.routing.output,
            Node::Bus(i) | Node::Folder(_, Some(i)) => s.routing.buses[i].output,
            _ => Output::Master,
        };
        let group = match n {
            Node::Track(i) if output == Output::Master && s.tracks[i].lane.bus => {
                let mine = |x: &&(u16, Names)| x.0 == s.tracks[i].lane.group;
                self.groups.iter().find(mine).map(|g| g.1.channel.clone())
            }
            _ => None,
        };
        let to = match output {
            Output::Off | Output::Port(_) => None,
            Output::Bus(id) => (s.routing.index(id)).map(|b| self.buses[b].channel.clone()),
            Output::Master => group.or_else(|| {
                // Everything passes this one, except itself.
                let main = s.routing.index(s.routing.main)?;
                let itself = matches!(n, Node::Bus(i) | Node::Folder(_, Some(i)) if i == main);
                (!itself).then(|| self.buses[main].channel.clone())
            }),
        };
        let away = matches!(output, Output::Off | Output::Port(_));
        let to = to.or_else(|| (!away).then(|| MASTER.into()));
        if let Output::Port(jack) = output {
            self.report.rough(told!(
                "{name:?} plays to outputs {jack} of the audio device. Other programs may send it to the master",
                name,
                jack = jack.label()
            ));
        }
        if output == Output::Off {
            self.report.rough(told!(
                "{name:?} has no output here. Other programs may send it to the master",
                name));
        }
        let solo = match n {
            Node::Track(i) => s.tracks[i].lane.solo,
            Node::Bus(i) | Node::Folder(_, Some(i)) => s.routing.buses[i].solo,
            _ => false,
        };
        self.xml
            .start("Channel")
            .attr("id", &channel)
            .attr("role", role)
            .attr("audioChannels", 2)
            .attr("solo", solo);
        if let Some(to) = to {
            self.xml.attr("destination", to);
        }
        let (volume, pan, mute, sends): (f64, f64, _, &[routing::Send]) = match n {
            Node::Track(i) => {
                let l = &s.tracks[i].lane;
                (l.volume, l.pan, l.mute, &l.routing.sends)
            }
            Node::Bus(i) | Node::Folder(_, Some(i)) => {
                let b = &s.routing.buses[i];
                (b.gain.into(), b.pan.into(), b.mute, &b.sends)
            }
            Node::Group(g) => (s.group_gain(g).into(), 0., false, &[]),
            Node::Folder(_, None) => (1., 0., false, &[]),
        };
        let mut params = vec![];
        match n {
            Node::Track(i) => self.devices(i, &mut params)?,
            Node::Bus(i) | Node::Folder(_, Some(i)) => self.bus_devices(i, &mut params)?,
            _ => {}
        }
        let (mute_id, pan_id, volume_id) = (self.id(), self.id(), self.id());
        self.xml
            .start("Mute")
            .attr("id", &mute_id)
            .attr("name", "Mute")
            .attr("value", mute)
            .end();
        self.real("Pan", &pan_id, "normalized", (0., 1.), (pan + 1.) / 2.);
        if !sends.is_empty() {
            self.xml.start("Sends");
            for x in sends {
                let Some(b) = s.routing.index(x.bus) else {
                    continue;
                };
                let (id, level) = (self.id(), self.id());
                self.xml
                    .start("Send")
                    .attr("id", id)
                    .attr("destination", &self.buses[b].channel)
                    .attr("type", if x.pre { "pre" } else { "post" });
                self.real("Volume", &level, "linear", (0., 2.), x.level.into());
                self.xml.end();
                params.push((Param::Send(x.bus), level));
            }
            self.xml.end();
        }
        self.real("Volume", &volume_id, "linear", (0., 2.), volume);
        self.xml.end();
        params.push((Param::Mute, mute_id));
        params.push((Param::Balance, pan_id));
        params.push((Param::Volume, volume_id));
        match n {
            Node::Track(i) => self.tracks[i].params = params,
            Node::Bus(i) | Node::Folder(_, Some(i)) => self.buses[i].params = params,
            _ => {}
        }
        self.rows(inside)?;
        self.xml.end();
        match n {
            Node::Track(i) => self.keep(i, &track),
            Node::Bus(i) | Node::Folder(_, Some(i)) => {
                let mut b = s.routing.buses[i].clone();
                b.effects = Default::default();
                b.modulation = Default::default();
                self.exact.buses.insert(track, b);
            }
            _ => {}
        }
        Ok(())
    }
    fn real(&mut self, name: &'static str, id: &str, unit: &str, range: (f64, f64), value: f64) {
        self.xml
            .start(name)
            .attr("id", id)
            .attr("name", name)
            .attr("unit", unit)
            .number("min", range.0)
            .number("max", range.1)
            .number("value", value)
            .end();
    }
    fn master(&mut self) {
        let track = self.id();
        self.xml
            .start("Track")
            .attr("id", track)
            .attr("name", "Master")
            .attr("contentType", "audio notes")
            .attr("loaded", true);
        self.xml
            .start("Channel")
            .attr("id", MASTER)
            .attr("role", "master")
            .attr("audioChannels", 2)
            .attr("solo", false);
        let (mute, pan, volume) = (self.id(), self.id(), self.id());
        self.xml
            .start("Mute")
            .attr("id", mute)
            .attr("name", "Mute")
            .attr("value", false)
            .end();
        self.real("Pan", &pan, "normalized", (0., 1.), 0.5);
        self.real("Volume", &volume, "linear", (0., 2.), self.s.master.into());
        self.xml.end().end();
    }

    /// What the format cannot say about a track.
    fn keep(&mut self, i: usize, key: &str) {
        let t = &self.s.tracks[i];
        let mut lane = t.lane.clone();
        let (clips, blank): (Vec<_>, Vec<_>) = std::mem::take(&mut lane.clips)
            .into_iter()
            .partition(|c| !c.is_blank());
        let slots = lane.slots.take();
        let mut samples = vec![];
        self.tell_past(t);
        let tape = self.tape(t);
        if t.sequence().is_ok() {
            lane.sequence = None;
            lane.notes.clear();
        } else {
            // Printed notes go along, for as long as the audio is the same.
            for m in &t.bank {
                samples.push(self.audio("samples/sample", m, 0, m.frames));
            }
        }
        lane.chain.clear();
        lane.modular = Default::default();
        lane.modulation = Default::default();
        lane.sound = Default::default();
        lane.plugin = None;
        lane.rig = None;
        lane.players.clear();
        let (mut ops, mut hidden, mut feel) = (vec![], vec![], vec![]);
        if let Ok(seq) = t.sequence() {
            let more = |e: &sequence::Expression| {
                !e.curves.is_empty() || e.lift.is_some() || !e.carry.is_empty()
            };
            let curved = |n: &&Note| !n.ops.mute && more(&n.expression);
            let notes = seq.notes.iter().filter(curved);
            feel.extend(notes.map(|n| (n.tick, n.key, n.expression)));
            for n in seq.notes.iter().filter(|n| !n.ops.is_default()) {
                match n.ops.mute {
                    true => hidden.push(*n),
                    false => ops.push((n.tick, n.key, n.ops)),
                }
            }
            if !ops.is_empty() {
                self.report.rough(told!(
                    "Chance, repeats and conditions of notes on {name:?} are kept for TrackCraft. \
                     Other programs always play them",
                    name = t.lane.name
                ));
            }
        }
        if !t.lane.carried().is_empty() {
            self.report.rough(told!(
                "Event curves on {name:?} are kept for TrackCraft. Other programs play its notes and \
                 events without them",
                name = t.lane.name
            ));
        }
        let stacked = clips.iter().chain(slots.iter().flatten().flatten());
        if stacked.into_iter().any(|c| c.takes.is_some()) {
            self.report.rough(told!(
                "The takes of clips on {name:?} are kept for TrackCraft. Other programs play the comp",
                name = t.lane.name
            ));
        }
        self.exact.tracks.insert(
            key.into(),
            Extra {
                lane,
                place: i,
                clips,
                blank: blank.into_iter().next(),
                slots,
                tape,
                ops,
                hidden,
                feel,
                samples,
                remotes: t
                    .lane
                    .plugin
                    .as_ref()
                    .map_or(Default::default(), |p| p.remotes.clone()),
                own: t.lane.plugin.as_ref().map(|p| Box::new(p.outline())),
                bases: t
                    .lane
                    .plugin
                    .iter()
                    .flat_map(|p| p.params())
                    .map(|p| p.base)
                    .collect(),
                on_fader: self.on_fader[i],
            },
        );
    }

    /// How the clips of a track share its notes.
    /// What clips behind the devices of their track are to other programs.
    fn tell_past(&mut self, t: &Track) {
        if t.lane.all_clips().any(|c| c.past) {
            let name = &t.lane.name;
            self.report.rough(told!(
                "Clips on {name:?} come in behind its devices. In other programs they go through them",
                name));
        }
    }
    fn tape(&mut self, t: &Track) -> Option<Box<Tape>> {
        let seq = t.lane.sequence.as_ref().filter(|_| t.lane.phrased())?;
        let name = &t.lane.name;
        let all = || t.lane.all_clips();
        if all().any(Clip::linked) {
            self.report.rough(told!(
                "Linked clips on {name:?} are linked in TrackCraft. For other programs each is a \
                 clip of its own",
                name));
        }
        if all().any(Clip::rings) {
            self.report.rough(told!(
                "Notes on {name:?} that ring on behind their clip end with it in other programs",
                name));
        }
        let clips = t.lane.clips.iter().zip(t.clip_ends());
        Some(Box::new(Tape {
            bars: seq.bars,
            phrases: seq.phrases.clone(),
            ends: clips.filter(|c| !c.0.is_blank()).map(|c| c.1).collect(),
            part: !self.whole,
        }))
    }

    fn devices(&mut self, i: usize, out: &mut Vec<(Param, String)>) -> Result<()> {
        let s = self.s;
        let t = &s.tracks[i];
        let l = &t.lane;
        let inner = |p: &Param| {
            let mut all = l.clips.iter().chain(l.slots.iter().flatten().flatten());
            all.any(|c| c.curves.iter().any(|c| c.param == *p))
        };
        let (gain, pan) = self.on_fader[i];
        let envelope = !gain && curve(l, &Param::Gain).is_some()
            || !pan && curve(l, &Param::Pan).is_some()
            || inner(&Param::Gain)
            || inner(&Param::Pan);
        let units = rack::of_lane(t, envelope);
        if units.is_empty() {
            return Ok(());
        }
        self.xml.start("Devices");
        for (unit, on) in units {
            if unit == Unit::Plugin {
                self.plugin(i, on, out)?;
                continue;
            }
            let mut samples = vec![];
            let mut source = None;
            if unit == Unit::Instrument {
                for m in &t.bank {
                    samples.push(self.audio("samples/sample", m, 0, m.frames));
                }
                let seq = t.sequence()?;
                if let Some(x) = seq.sample {
                    source = Some(self.audio("samples/source", &t.media, seq.frames(), x.len));
                }
            }
            let state = rack::state(t, unit, &samples, source.as_deref())?;
            let name = rack::name(Some(t), unit);
            let role = unit.role(Some(l));
            self.device(Owner::Track(i), unit, on, &name, role, state, out)?;
        }
        self.xml.end();
        self.report
            .rough("TrackCraft instruments and effects only sound in TrackCraft. Export stems too");
        Ok(())
    }
    fn bus_devices(&mut self, i: usize, out: &mut Vec<(Param, String)>) -> Result<()> {
        let b = &self.s.routing.buses[i];
        let units = rack::of_bus(b);
        if units.is_empty() {
            return Ok(());
        }
        self.xml.start("Devices");
        for (unit, on) in units {
            let name = rack::name(None, unit);
            let state = rack::bus_state(b, unit);
            self.device(Owner::Bus(b.id), unit, on, &name, "audioFX", state, out)?;
        }
        self.xml.end();
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    fn device(
        &mut self,
        owner: Owner,
        unit: Unit,
        on: bool,
        name: &str,
        role: &str,
        state: serde_json::Value,
        out: &mut Vec<(Param, String)>,
    ) -> Result<()> {
        let lane = match owner {
            Owner::Track(i) => Some(&self.s.tracks[i].lane),
            _ => None,
        };
        let loaded = lane.is_none_or(|l| match unit {
            Unit::Instrument => !l.rest.instrument,
            Unit::Container => !l.rig.as_ref().is_some_and(|r| r.off),
            Unit::Modular => !l.rest.patch,
            Unit::Insert(i) => !l.chain.get(i).is_some_and(|d| d.off),
            _ => true,
        });
        let id = self.id();
        self.xml
            .start("BuiltinDevice")
            .attr("id", id)
            .attr("name", name)
            .attr("deviceID", unit.id())
            .attr("deviceName", name)
            .attr("deviceRole", role)
            .attr("deviceVendor", rack::VENDOR)
            .attr("loaded", loaded);
        let params = rack::params(self.s, owner, unit);
        if !params.is_empty() {
            self.xml.start("Parameters");
            for (n, p) in params.into_iter().enumerate() {
                let (label, value) = rack::shown(self.s, owner, &p).unwrap_or_default();
                let id = self.id();
                self.xml
                    .start("RealParameter")
                    .attr("id", &id)
                    .attr("name", label)
                    .attr("parameterID", n)
                    .attr("unit", "normalized")
                    .number("min", 0.)
                    .number("max", 1.)
                    .number("value", value.into())
                    .end();
                out.push((p, id));
            }
            self.xml.end();
        }
        self.enabled(on);
        if unit == Unit::Modulators {
            self.report.rough(
                "Modulators are kept for TrackCraft. In other programs every setting stays where \
                 its knob or curve is",
            );
        }
        let file = format!("plugins/device-{}.json", self.files.len() + 1);
        self.files.push((
            file.clone(),
            Item::Bytes(serde_json::to_vec_pretty(&state)?),
        ));
        self.xml.start("State").attr("path", file).end();
        self.xml.end();
        Ok(())
    }
    fn enabled(&mut self, on: bool) {
        let id = self.id();
        self.xml
            .start("Enabled")
            .attr("id", id)
            .attr("name", "On/Off")
            .attr("value", on)
            .end();
    }
    fn plugin(&mut self, i: usize, on: bool, out: &mut Vec<(Param, String)>) -> Result<()> {
        let Some(p) = &self.s.tracks[i].lane.plugin else {
            return Ok(());
        };
        let vst = p.path().extension().is_some_and(|e| e == "vst3");
        let state = p.state().bytes()?;
        let (element, id, state, ext) = match vst {
            true => {
                let hex = p.id().to_ascii_lowercase();
                let id = match hex.len() == 32 && hex.is_ascii() {
                    true => format!(
                        "{}-{}-{}-{}-{}",
                        &hex[..8],
                        &hex[8..12],
                        &hex[12..16],
                        &hex[16..20],
                        &hex[20..]
                    ),
                    false => hex,
                };
                let state = preset::pack(p.id(), state);
                ("Vst3Plugin", id, state, "vstpreset")
            }
            false => (
                "ClapPlugin",
                p.id().to_string(),
                state.to_vec(),
                "clap-preset",
            ),
        };
        let own = self.id();
        self.xml
            .start(element)
            .attr("id", own)
            .attr("name", p.name())
            // Where it was on this computer, for finding it here again.
            .attr("comment", short(p.path()))
            .attr("deviceID", id)
            .attr("deviceName", p.name())
            .attr(
                "deviceRole",
                if p.instrument() {
                    "instrument"
                } else {
                    "audioFX"
                },
            )
            .attr("loaded", !self.s.tracks[i].lane.rest.plugin);
        self.xml.start("Parameters");
        for x in p.params() {
            let id = self.id();
            self.xml
                .start("RealParameter")
                .attr("id", &id)
                .attr("name", &x.name)
                // Identifiers use all 32 bits, and the format has signed ones.
                .attr("parameterID", x.id as i32)
                .attr("unit", if vst { "normalized" } else { "linear" })
                .number("min", x.min)
                .number("max", x.max)
                .number("value", x.value)
                .end();
            out.push((
                Param::Plugin {
                    plugin: p.id().into(),
                    id: x.id,
                },
                id,
            ));
        }
        self.xml.end();
        self.enabled(on);
        let file = format!("plugins/plugin-{}.{ext}", self.files.len() + 1);
        self.files.push((file.clone(), Item::Bytes(state)));
        self.xml.start("State").attr("path", file).end();
        self.xml.end();
        Ok(())
    }

    /// Audio that goes into the archive once, and its name there.
    fn audio(&mut self, name: &str, m: &Arc<Media>, from: u64, len: u64) -> String {
        for (name, item) in &self.files {
            if let Item::Audio(x, a, b) = item {
                if Arc::ptr_eq(x, m) && (*a, *b) == (from, len) {
                    return name.clone();
                }
            }
        }
        let name = format!("{name}-{}.wav", self.files.len() + 1);
        self.files
            .push((name.clone(), Item::Audio(m.clone(), from, len)));
        name
    }

    fn arrangement(&mut self, tempo: &str, meter: &str) -> Result<()> {
        let s = self.s;
        let id = self.id();
        self.xml.start("Arrangement").attr("id", id);
        let id = self.id();
        self.xml
            .start("Lanes")
            .attr("id", id)
            .attr("timeUnit", "beats");
        for i in 0..s.tracks.len() {
            let id = self.id();
            let track = self.tracks[i].track.clone();
            self.xml.start("Lanes").attr("id", id).attr("track", track);
            let id = self.id();
            self.xml.start("Clips").attr("id", id);
            let t = &s.tracks[i];
            for (c, end) in t.lane.clips.iter().zip(t.clip_ends()) {
                if c.is_blank() {
                    continue;
                }
                // Another program would play what later clips cover.
                match c.end() == end {
                    true => self.clip(i, c, false)?,
                    false => self.clip(i, &shown(c, end), false)?,
                }
            }
            self.xml.end();
            let l = &s.tracks[i].lane;
            let (gain, pan) = self.on_fader[i];
            let mut curves: Vec<(Param, Curve, f64)> = vec![];
            for p in [Param::Gain, Param::Pan] {
                if let Some(c) = curve(l, &p) {
                    curves.push(match p {
                        Param::Gain if gain => (Param::Volume, c, l.volume),
                        Param::Pan if pan => (Param::Balance, c, 1.),
                        p => (p, c, 1.),
                    });
                }
            }
            let others = l.curves.iter().filter(|c| !c.param.envelope());
            curves.extend(others.map(|c| (c.param.clone(), c.clone(), 1.)));
            self.lines(Owner::Track(i), &l.name, curves);
            self.xml.end();
        }
        for i in 0..s.routing.buses.len() {
            let b = &s.routing.buses[i];
            if b.curves.is_empty() {
                continue;
            }
            let id = self.id();
            let track = self.buses[i].track.clone();
            self.xml.start("Lanes").attr("id", id).attr("track", track);
            let curves = b.curves.iter().map(|c| (c.param.clone(), c.clone(), 1.));
            self.lines(Owner::Bus(b.id), &b.name, curves.collect());
            self.xml.end();
        }
        self.xml.end();
        self.tempo(tempo, meter);
        self.xml.end();
        Ok(())
    }
    fn tempo(&mut self, bpm: &str, meter: &str) {
        let map = self.s.sections();
        if !self.s.cues.is_empty() {
            let id = self.id();
            self.xml.start("Markers").attr("id", id);
            for f in &self.s.cues {
                self.xml
                    .start("Marker")
                    .number("time", self.clock.beat(f.frame as f64))
                    .attr("name", &f.name);
                if !f.comment.is_empty() {
                    self.xml.attr("comment", &f.comment);
                }
                self.xml.end();
            }
            self.xml.end();
        }
        if map.len() == 1 {
            return;
        }
        let id = self.id();
        self.xml
            .start("TempoAutomation")
            .attr("id", id)
            .attr("unit", "bpm");
        self.xml.start("Target").attr("parameter", bpm).end();
        for p in self.s.tempo.points.iter() {
            self.xml
                .start("RealPoint")
                .number("time", tempo::beat_of(p.at))
                .number("value", p.bpm.f64())
                .attr("interpolation", if p.ramp { "linear" } else { "hold" })
                .end();
        }
        let steps = map.iter().enumerate();
        for (i, x) in steps.filter(|_| self.s.tempo.points.is_empty()) {
            if i == 0 || map[i - 1].bpm != x.bpm {
                self.xml
                    .start("RealPoint")
                    .number("time", x.beats)
                    .number("value", x.bpm.f64())
                    .attr("interpolation", "hold")
                    .end();
            }
        }
        self.xml.end();
        let id = self.id();
        self.xml.start("TimeSignatureAutomation").attr("id", id);
        self.xml.start("Target").attr("parameter", meter).end();
        // Every section begins a bar, whatever it changes.
        for x in map.iter().filter(|x| x.lead == 0.) {
            self.xml
                .start("TimeSignaturePoint")
                .number("time", x.beats)
                .attr("numerator", x.meter)
                .attr("denominator", x.under)
                .end();
        }
        self.xml.end();
    }
    /// Curves of a track or bus, each with a factor for its values.
    fn lines(&mut self, owner: Owner, name: &str, curves: Vec<(Param, Curve, f64)>) {
        for (param, c, factor) in curves {
            if c.points.is_empty() {
                continue;
            }
            let names = match owner {
                Owner::Track(i) => &self.tracks[i],
                Owner::Bus(id) => match self.s.routing.index(id) {
                    Some(i) => &self.buses[i],
                    None => continue,
                },
                Owner::Clip(..) | Owner::Slot(..) => continue,
            };
            let Some(target) = names.param(&param).map(String::from) else {
                self.report.lost(told!(
                    "Automation on {name:?} of {label:?}, which is no longer there",
                    name = own(name),
                    label = own(&c.label)
                ));
                continue;
            };
            let place = |at: u64| self.clock.beat(at as f64);
            let points = match param {
                Param::Mute => super::super::song::switched(&c.points),
                _ => super::super::song::straight(&c.points),
            };
            let points: Vec<_> = points
                .iter()
                .map(|p| (place(p.at), f64::from(p.value) * factor, p.shape))
                .collect();
            if c.points
                .iter()
                .any(|p| matches!(p.shape, Shape::Curve(_) | Shape::Smooth(..)))
            {
                self.report
                    .rough("Bent automation is written as short straight lines");
            }
            self.points(&param, &target, &points);
        }
    }
    fn points(&mut self, param: &Param, target: &str, points: &[(f64, f64, Shape)]) {
        let id = self.id();
        let (unit, scale) = self.unit(param);
        self.xml.start("Points").attr("id", id);
        if let Some(unit) = unit {
            self.xml.attr("unit", unit);
        }
        self.xml.start("Target").attr("parameter", target).end();
        for (time, value, shape) in points {
            if *param == Param::Mute {
                self.xml
                    .start("BoolPoint")
                    .number("time", *time)
                    .attr("value", *value >= 0.5)
                    .end();
                continue;
            }
            self.xml
                .start("RealPoint")
                .number("time", *time)
                .number("value", scale.0 + value * scale.1)
                .attr(
                    "interpolation",
                    if *shape == Shape::Hold {
                        "hold"
                    } else {
                        "linear"
                    },
                )
                .end();
        }
        self.xml.end();
    }
    /// The unit of a parameter in the file, and its range from 0 to 1.
    fn unit(&self, p: &Param) -> (Option<&'static str>, (f64, f64)) {
        match p {
            Param::Volume | Param::Send(_) => (Some("linear"), (0., 2.)),
            Param::Mute => (None, (0., 1.)),
            Param::Plugin { plugin, id } => {
                let all = self.s.tracks.iter().filter_map(|t| t.lane.plugin.as_ref());
                let found = all
                    .filter(|x| x.id() == plugin)
                    .find_map(|x| x.params().iter().find(|x| x.id == *id));
                let range = found.map_or((0., 1.), |x| (x.min, x.max - x.min));
                (Some("linear"), range)
            }
            _ => (Some("normalized"), (0., 1.)),
        }
    }

    fn clip(&mut self, i: usize, c: &Clip, slot: bool) -> Result<()> {
        match c.reel.is_some() {
            true => self.clip_of_events(i, c, slot),
            false => self.stretch(i, c, None, slot),
        }
    }
    /// A clip without events, or an event that starts at frame `inner`.
    fn stretch(&mut self, i: usize, c: &Clip, inner: Option<u64>, slot: bool) -> Result<()> {
        let s = self.s;
        let t = &s.tracks[i];
        // The kind of the clip counts, whatever else is on its track.
        let keys = inner.is_none() && t.keys(c);
        let score = || t.sequence().ok().filter(|_| keys);
        let media = t.media_for(if keys { mixed::Kind::Notes } else { mixed::Kind::Audio });
        // A clip with notes of its own says nothing about those of others.
        let own = t.apart(c);
        let c = own.as_ref().map_or(c, |own| &own.1);
        let entry = if slot {
            c.cue().entry.min(c.len - 1)
        } else {
            0
        };
        // A launched clip plays from its entry at time zero.
        let start = match inner {
            Some(at) => at as i64,
            None if slot => -(entry as i64),
            None => c.start as i64,
        };
        let clock = match score() {
            // Under a tempo curve launched notes keep to the tempo of the track.
            Some(seq) if slot => self.clock.launched(seq.bpm),
            _ => self.clock.clone(),
        };
        let beats =
            |from: i64, len: u64| clock.beat((from + len as i64) as f64) - clock.beat(from as f64);
        let seq = own
            .as_ref()
            .map(|own| own.0.clone())
            .or_else(score);
        let warp = c
            .elastic
            .as_ref()
            .filter(|w| !w.reversed())
            .and_then(|_| Warp::of(c).ok());
        if c.elastic.as_ref().is_some_and(|w| w.reversed()) {
            self.report
                .rough("Reversed clips are written as they sound. TrackCraft can still edit them");
        }
        // Content time of a media frame. Notes count beats from the beginning
        // of their sequence and stretched audio from that of the clip. Audio
        // at its own speed has the seconds of its file.
        let origin = match (&seq, &warp) {
            (Some(_), _) => start as f64 - c.offset as f64,
            _ => start as f64,
        };
        let raw = seq.is_none() && warp.is_none();
        let base = clock.beat(origin);
        // Notes that keep to one tempo do so before and after their clip, too.
        let even = seq.as_ref().filter(|_| !s.tempo.is_default()).map(|q| {
            let pace = match slot {
                true => 1.,
                false => c.beats_in_one(q.bpm, &s.sections()),
            };
            q.bpm.f64() * pace / (60. * RATE as f64)
        });
        let place = |frame: f64| match (raw, seq.is_some()) {
            (_, true) if c.flow.is_some() => c.flow.as_ref().map_or(0., |f| f.beats(frame)),
            (_, true) if even.is_some() => frame * even.unwrap_or(0.),
            (true, _) => frame / RATE as f64,
            (_, true) => clock.beat(origin + frame) - base,
            _ => clock.beat(origin + frame - c.offset as f64) - base,
        };
        let cue = c.cue();
        self.xml
            .start("Clip")
            .number("time", clock.beat((start + entry as i64) as f64))
            .number("duration", beats(start + entry as i64, c.len - entry))
            .attr("contentTimeUnit", if raw { "seconds" } else { "beats" })
            .number("playStart", place((c.offset + entry) as f64));
        if slot {
            self.xml
                .number("playStop", place((c.offset + c.len) as f64));
            if cue.looped {
                let (a, b) = c.loop_range();
                self.xml
                    .number("loopStart", place((c.offset + a) as f64))
                    .number("loopEnd", place((c.offset + b) as f64));
            }
        }
        if let Some((r, seq)) = c.repeat().filter(|_| !slot).zip(seq.as_ref()) {
            let swing = t.lane.swing;
            let time = |tick: u32| match &c.flow {
                Some(f) => f.beats_to(tick, swing),
                None => place(seq.frame(tick, swing) as f64),
            };
            self.xml
                .number("loopStart", time(r.from))
                .number("loopEnd", time(r.end()));
            let map = s.sections();
            let here = map.iter().filter(|x| x.frame < c.end() && x.end > c.start);
            if c.flow.is_none() && even.is_none() && here.clone().any(|x| x.bpm != map[0].bpm) {
                self.report.rough(told!(
                    "Loops on {name:?} keep their tempo where that of the project changes. Other \
                     programs may follow it",
                    name = t.lane.name
                ));
            }
        }
        // Only the part of a fade that the clip shows.
        let inside = |f: Option<(u64, u64)>, end: bool| -> f64 {
            let (from, to) = (c.offset, c.offset + c.len);
            match f {
                Some((_, b)) if !end && b > from => beats(start, b.min(to) - from),
                Some((a, _)) if end && a < to => {
                    let len = to - a.max(from);
                    beats(start + (c.len - len) as i64, len)
                }
                _ => 0.,
            }
        };
        let (up, down) = (inside(c.fade_in, false), inside(c.fade_out, true));
        if up > 0. || down > 0. {
            self.xml
                .attr("fadeTimeUnit", "beats")
                .number("fadeInTime", up)
                .number("fadeOutTime", down);
            if c.level.shape != Default::default() {
                self.report
                    .rough("Curved fades are written with their length only");
            }
        }
        self.dress(c);

        // Levels and pitch, as expressions of the content.
        let mut lines: Vec<Expression> = vec![];
        if seq.is_none() && c.is_event() {
            lines = self.event_lines(c, &place);
        } else if seq.is_none() {
            let first = place(c.offset as f64);
            let gain = f64::from(c.level.gain);
            if !c.level.envelope.is_empty() {
                let points = c.level.envelope.iter();
                let points = points.map(|p| (place(p.0 as f64), f64::from(p.1) * gain));
                lines.push(("gain", "linear", points.collect()));
            } else if c.level.gain != 1. {
                lines.push(("gain", "linear", vec![(first, gain)]));
            }
            if c.level.pan != 0. {
                let pan = (f64::from(c.level.pan) + 1.) / 2.;
                lines.push(("pan", "normalized", vec![(first, pan)]));
            }
        }
        if seq.is_none() {
            let first = place(c.offset as f64);
            if let Some(w) = warp.as_ref().filter(|w| !w.glide().is_empty()) {
                let at = |s: u64| place(c.offset as f64 + w.time_of(s as f64));
                let line = super::super::song::events::curve_of_pitch(w).into_iter();
                let line = line.map(|(s, cents)| (at(s), cents / 100.));
                lines.push(("transpose", "semitones", line.collect()));
            } else if let Some(w) = &warp {
                let cents = f64::from(w.cents());
                let points: Vec<_> = match w.bend() {
                    [] if w.cents() == 0 => vec![],
                    [] => vec![(first, cents / 100.)],
                    bend => {
                        let at = |s: u64| place(c.offset as f64 + w.time_of(s as f64));
                        let b = bend.iter();
                        b.map(|b| (at(b.0), (cents + f64::from(b.1)) / 100.))
                            .collect()
                    }
                };
                if !points.is_empty() {
                    lines.push(("transpose", "semitones", points));
                }
            }
        }
        // Those of an event are among its levels.
        let curves = c.curves.iter().filter(|x| !x.points.is_empty() && !c.is_event());
        let curves: Vec<_> = curves.collect();
        let nested = !lines.is_empty() || !curves.is_empty();
        if nested {
            let id = self.id();
            self.xml.start("Lanes").attr("id", id);
        }
        match (&seq, &warp) {
            (Some(seq), _) => self.notes(t, seq, c, place),
            (_, warp) => {
                let known = self.media[i].clone();
                let file =
                    known.unwrap_or_else(|| self.audio("audio/track", media, 0, media.frames));
                self.media[i] = Some(file.clone());
                if let Some(w) = warp {
                    let id = self.id();
                    self.xml
                        .start("Warps")
                        .attr("id", id)
                        .attr("timeUnit", "beats")
                        .attr("contentTimeUnit", "seconds");
                    self.source(media, &file, Some(w.style().mode));
                    for (source, at) in w.anchors() {
                        self.xml
                            .start("Warp")
                            .number("time", place((c.offset + at) as f64))
                            .number("contentTime", *source as f64 / RATE as f64)
                            .end();
                    }
                    self.xml.end();
                } else {
                    self.source(media, &file, None);
                }
            }
        }
        lines.into_iter().for_each(|l| self.shade(l));
        for x in curves {
            let Some(target) = self.tracks[i].param(&x.param).map(String::from) else {
                self.report.lost(told!(
                    "Automation in a clip on {name:?} of {label:?}, which is no longer there",
                    name = t.lane.name,
                    label = x.label
                ));
                continue;
            };
            let points: Vec<_> = super::super::song::straight(&x.points)
                .iter()
                .map(|p| (place(p.at as f64), f64::from(p.value), p.shape))
                .collect();
            self.points(&x.param, &target, &points);
        }
        if nested {
            self.xml.end();
        }
        self.xml.end();
        Ok(())
    }
    /// Name, colour and remarks of a clip or an event.
    fn dress(&mut self, c: &Clip) {
        let tag = c.tag.as_deref();
        let name = tag.map_or(&c.cue().name, |t| &t.name);
        let hue = tag.map_or(c.cue().color, |t| t.color);
        if !name.is_empty() {
            self.xml.attr("name", name);
        }
        if hue > 0 {
            let hue = super::super::PALETTE[usize::from(hue - 1) % 12];
            self.xml.attr("color", color(hue));
        }
        if c.silent || c.off {
            self.xml.attr("enable", false);
        }
        if !c.comment.is_empty() {
            self.xml.attr("comment", &c.comment);
        }
    }
    fn source(&mut self, m: &Media, file: &str, mode: Option<Mode>) {
        let id = self.id();
        self.xml.start("Audio").attr("id", id);
        if let Some(mode) = mode {
            self.xml.attr(
                "algorithm",
                match mode {
                    Mode::Stretch => "stretch",
                    Mode::Raw => "repitch",
                    Mode::Slice => "slice",
                    Mode::Grain => "grain",
                    Mode::Mix => "mix",
                    Mode::Voice => "voice",
                    Mode::Light => "light",
                    Mode::Cycle => "cycle",
                    Mode::Hits => "hits",
                },
            );
        }
        self.xml
            .attr("timeUnit", "seconds")
            .attr("channels", 2)
            .attr("sampleRate", form(self.s, m, (0, m.frames)).0.hz())
            .number("duration", m.frames as f64 / RATE as f64);
        self.xml.start("File").attr("path", file).end();
        self.xml.end();
    }
    fn notes(&mut self, t: &Track, seq: &Sequence, c: &Clip, place: impl Fn(f64) -> f64) {
        let id = self.id();
        self.xml.start("Notes").attr("id", id);
        let swing = t.lane.swing;
        let channel = if seq.percussive() { 9 } else { 0 };
        for n in seq.notes.iter().filter(|n| !n.ops.mute) {
            let frame = |tick| match &c.flow {
                Some(f) => f.frame(f.tick_of(tick, swing)),
                None => seq.frame(tick, swing),
            };
            let (on, off) = (frame(n.tick), frame(n.tick + n.len));
            if !self.whole && (off <= c.offset || on >= c.offset + c.len) {
                continue;
            }
            let (time, end) = match &c.flow {
                Some(f) => (f.beats_to(n.tick, swing), f.beats_to(n.tick + n.len, swing)),
                None => (place(on as f64), place(off as f64)),
            };
            let level = f64::from(n.velocity) / 127.;
            self.xml
                .start("Note")
                .number("time", time)
                .number("duration", end - time)
                .attr("channel", channel)
                .attr("key", n.key)
                .number("vel", level)
                .number(
                    "rel",
                    n.expression.lift.map_or(level, |v| f64::from(v) / 127.),
                );
            self.expression(n, end - time);
            self.xml.end();
        }
        self.xml.end();
        if t.lane.swing > 0 {
            self.report
                .rough("Swing is written into the times of the notes");
        }
        if !seq.fx.is_empty() {
            self.report.rough(told!(
                "Note effects on {name:?} are TrackCraft devices. Other programs play the plain notes",
                name = t.lane.name
            ));
        }
    }
    fn shade(&mut self, (what, unit, points): Expression) {
        let id = self.id();
        self.xml.start("Points").attr("id", id).attr("unit", unit);
        self.xml.start("Target").attr("expression", what).end();
        for (time, value) in points {
            self.xml
                .start("RealPoint")
                .number("time", time)
                .number("value", value)
                .attr("interpolation", "linear")
                .end();
        }
        self.xml.end();
    }
    /// Expression of one note, with times counted from its start.
    fn expression(&mut self, n: &Note, len: f64) {
        let place = |t: u16| f64::from(t) / f64::from(LIFE) * len;
        let mut lines: Vec<Expression> = vec![];
        for lane in [
            Move::Pan,
            Move::Pitch,
            Move::Gain,
            Move::Timbre,
            Move::Pressure,
        ] {
            let points = n.expression.points(lane);
            if points.is_empty() {
                continue;
            }
            let (name, unit) = match lane {
                Move::Pan => ("pan", "normalized"),
                Move::Pitch => ("transpose", "semitones"),
                Move::Gain => ("gain", "linear"),
                Move::Timbre => ("timbre", "normalized"),
                Move::Pressure => ("pressure", "normalized"),
            };
            let value = |v: i16| match lane {
                Move::Pan | Move::Timbre => (f64::from(v) / 1000. + 1.) / 2.,
                Move::Pitch => f64::from(v) / 100.,
                _ => f64::from(v) / 1000.,
            };
            let points = points.iter().map(|p| (place(p.0), value(p.1)));
            lines.push((name, unit, points.collect()));
        }
        if lines.is_empty() {
            return;
        }
        let many = lines.len() > 1;
        if many {
            let id = self.id();
            self.xml.start("Lanes").attr("id", id);
        }
        lines.into_iter().for_each(|l| self.shade(l));
        if many {
            self.xml.end();
        }
    }

    fn scenes(&mut self) -> Result<()> {
        let s = self.s;
        let filled = |t: &Track| {
            let slots = t.lane.slots.as_ref();
            slots.map_or(0, |s| {
                s.iter().rposition(Option::is_some).map_or(0, |i| i + 1)
            })
        };
        let count = s.tracks.iter().map(filled).max().unwrap_or(0);
        let mut named = s.launcher.scenes.iter();
        let named = named.rposition(|x| *x != Default::default());
        let count = count.max(named.map_or(0, |i| i + 1));
        self.xml.start("Scenes");
        for i in 0..count {
            let id = self.id();
            let scene = s.scene(i);
            self.xml.start("Scene").attr("id", id);
            if !scene.name.is_empty() {
                self.xml.attr("name", &scene.name);
            }
            if scene.color > 0 {
                let hue = super::super::PALETTE[usize::from(scene.color - 1) % 12];
                self.xml.attr("color", color(hue));
            }
            if !scene.comment.is_empty() {
                self.xml.attr("comment", &scene.comment);
            }
            let id = self.id();
            self.xml
                .start("Lanes")
                .attr("id", id)
                .attr("timeUnit", "beats");
            for t in 0..s.tracks.len() {
                let slots = s.tracks[t].lane.slots.as_ref();
                let Some(c) = slots.and_then(|x| x.get(i)?.as_ref()) else {
                    continue;
                };
                let id = self.id();
                let track = self.tracks[t].track.clone();
                self.xml
                    .start("ClipSlot")
                    .attr("id", id)
                    .attr("track", track)
                    .attr("hasStop", true);
                self.clip(t, c, true)?;
                self.xml.end();
            }
            self.xml.end().end();
        }
        self.xml.end();
        Ok(())
    }
}

/// The part of a clip that is heard ahead of the one that lies on it.
fn shown(c: &Clip, end: u64) -> Clip {
    let len = end.saturating_sub(c.start).max(1);
    c.slice(0, c.start + len).unwrap_or_else(|| c.clone())
}
/// The gain or pan curve ahead of a track's devices, wherever it is kept.
fn curve(l: &Lane, p: &Param) -> Option<Curve> {
    let own = l.curves.iter().find(|c| c.param == *p);
    if let Some(c) = own.filter(|c| !c.points.is_empty()) {
        return Some(c.clone());
    }
    let (points, norm): (_, fn(f32) -> f32) = match p {
        Param::Gain => (&l.automation, |v| v / 2.),
        _ => (&l.pan_curve, |v| (v + 1.) / 2.),
    };
    let shape = if l.stepped {
        Shape::Hold
    } else {
        Shape::Linear
    };
    let points: Vec<_> = points
        .iter()
        .map(|x| Point::new(x.0, norm(x.1), shape))
        .collect();
    (!points.is_empty()).then(|| Curve {
        param: p.clone(),
        label: String::new(),
        points,
    })
}
