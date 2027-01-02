// SPDX-License-Identifier: GPL-3.0-or-later
use crate::lang::{known, own};
use super::*;
use crate::{
    audio::{exact::Exact as _, sound},
    session::{
        expression::{self, LIFE},
        interchange::{
            nearest,
            song::{
                clean,
                events::Inner,
                express, Body, Builder, Gear, Goal, Line, Out, Pace, Piece, Role, Song,
                Sound, Strip, Tone, What,
            },
            xml::Element,
            Fate, MAX_STATE, MAX_TEXT,
        },
        launcher::Scene,
        stretch::{Mode, Progress, Style},
    },
};
use std::collections::HashMap;

/// Tracks with buses, and clips, a file may have before the rest is left out. A
/// project of our own always fits.
const MAX_STRIPS: usize = 2 * (MAX_TRACKS + crate::audio::routing::MAX_BUSES);
const MAX_CLIPS: usize = 100_000;
const MAX_TONES: usize = 1_000_000;

type Reader = Archive<BufReader<File>>;

/// How a value in the file maps to 0 to 1.
#[derive(Clone, Copy, Debug)]
enum Scale {
    /// A fader up to twice unity, whose unit the points name.
    Fader,
    Pan,
    Switch,
    Range(f64, f64),
    /// A module's parameter, and what turns the file's unit into its own.
    Module(sound::Kind, usize, Unity),
}
/// Units of the devices every program has.
#[derive(Clone, Copy, Debug)]
enum Unity {
    Plain,
    /// Seconds in the file and milliseconds here.
    Time,
    /// 0 to 100 percent of compression as a ratio.
    Ratio,
}
impl Unity {
    fn plain(self, v: f64, unit: &str) -> f64 {
        match self {
            Self::Time => v * 1000.,
            Self::Ratio if unit == "linear" && v >= 1. => v,
            Self::Ratio => 1. / (1. - (v / 100.).clamp(0., 0.95)),
            Self::Plain if unit == "linear" => 20. * v.max(1e-6).xlog10(),
            Self::Plain => v,
        }
    }
}
fn linear(v: f64, unit: &str) -> f64 {
    match unit {
        "decibel" => 10f64.xpowf(v / 20.),
        "percent" => v / 100.,
        _ => v,
    }
}
/// -1 left to 1 right.
fn sides(v: f64, unit: &str) -> f64 {
    let pan = match unit {
        "linear" => v,
        "percent" => v / 50. - 1.,
        _ => v * 2. - 1.,
    };
    // Halving and doubling leaves the last digits of plain values wrong.
    (pan * 1e12).round() / 1e12
}
impl Scale {
    fn norm(self, v: f64, unit: &str) -> f64 {
        match self {
            Self::Fader => linear(v, unit) / 2.,
            Self::Pan => (sides(v, unit) + 1.) / 2.,
            Self::Switch => v,
            Self::Range(a, b) if b > a => (v - a) / (b - a),
            Self::Range(..) => 0.,
            Self::Module(kind, i, how) => kind
                .specs()
                .get(i)
                .map_or(0., |s| f64::from(s.norm(how.plain(v, unit) as f32))),
        }
    }
}

struct Read<'a> {
    zip: Reader,
    song: Song,
    /// Content timelines that clips elsewhere may play as well.
    lines: HashMap<String, Element<'a>>,
    /// Parameters by name, with the strip they belong to.
    params: HashMap<String, (usize, Goal, Scale)>,
    channels: HashMap<String, usize>,
    tracks: HashMap<String, usize>,
    /// Where channels want to go, by strip: outputs and sends.
    outs: Vec<(usize, Option<String>, Option<usize>)>,
    sends: Vec<(usize, String, f64, bool)>,
    master: String,
    clock: Clock,
    ours: bool,
    clips: usize,
    tones: usize,
    /// Pairs of loops and clips inside them that were looked at.
    pairs: usize,
    /// Parameters of the master, which nothing here can move.
    fixed: Vec<String>,
    report: &'a mut Report,
}

/// Read a project and its audio.
pub fn read(path: &Path, progress: &Progress, report: &mut Report) -> Result<(Session, String)> {
    ensure!(path.is_file(), "Select a regular .dawproject file");
    let mut zip = Archive::open(BufReader::with_capacity(1 << 16, File::open(path)?))?;
    let text = zip.read("project.xml", MAX_TEXT)?;
    let doc = Document::parse(text).context("project.xml")?;
    let root = doc.root();
    ensure!(root.name() == "Project", "This is not a DAWproject file");
    let meta = match zip.has("metadata.xml") {
        true => Document::parse(zip.read("metadata.xml", 1 << 20)?).ok(),
        false => None,
    };
    let about = |name: &str| -> String {
        let text = meta.as_ref().and_then(|m| m.root().child(name));
        let text = text.map_or(String::new(), |t| t.text().into_owned());
        text.trim().chars().take(range::Info::LONGEST).collect()
    };
    let title = about("Title");
    let ours = root
        .child("Application")
        .and_then(|a| a.attr("name"))
        .is_some_and(|n| n == "TrackCraft");
    if let Some(version) = root.attr("version").filter(|v| !v.starts_with("1.")) {
        report.rough(told!(
            "The file has format version {version}, and 1.0 is known here",
            version = version.into_owned()));
    }
    let mut read = Read {
        zip,
        song: Song::default(),
        lines: HashMap::new(),
        params: HashMap::new(),
        channels: HashMap::new(),
        tracks: HashMap::new(),
        outs: vec![],
        sends: vec![],
        master: String::new(),
        clock: Clock::steady(120.into()),
        ours,
        clips: 0,
        tones: 0,
        pairs: 0,
        fixed: vec![],
        report,
    };
    read.project(root)?;
    let kept = read.song.exact.as_ref().filter(|x| x.info.valid());
    let title = match kept {
        // The piece may have another name than the project.
        Some(x) if super::write::song_title(&x.info, &x.title).trim() == title => x.title.clone(),
        _ => title,
    };
    let ours = kept.is_some();
    // Where the project works at the rate of its audio, that is heard as it is.
    let own = kept.map_or(Rate::FILE, |x| x.rate);
    let Read {
        mut zip,
        song,
        report,
        ..
    } = read;
    // Each file is unpacked and read once, whoever plays it.
    let mut known: HashMap<String, Arc<Media>> = HashMap::new();
    let mut fetch = |name: &str| -> Result<Arc<Media>> {
        if let Some(m) = known.get(name) {
            return Ok(m.clone());
        }
        let mut file = NamedTempFile::new()?;
        zip.copy(name, &mut file, |_| progress.step(0))?;
        let mut done = decode::decode_for(file.path(), Default::default(), own, progress)?;
        let media = done.parts.pop().context("This file holds no audio")?.media;
        known.insert(name.into(), media.clone());
        Ok(media)
    };
    let mut s = Builder {
        fetch: &mut fetch,
        progress,
        report,
        pieces: 0,
    }
    .build(song)?;
    s.hosted_mut(&mut |p| {
        let near = p.path().to_str().filter(|t| t.starts_with("~/"));
        if let Some(path) = near.map(long) {
            p.relocate(path);
        }
    });
    if !ours {
        (s.info.author, s.info.comments) = (about("Artist"), about("Comment"));
        (s.info.album, s.info.year) = (about("Album"), about("Year"));
    }
    Ok((s, title))
}

fn unit_of(e: Element, inherited: bool) -> bool {
    match e.attr("timeUnit").as_deref() {
        Some("seconds") => false,
        Some(_) => true,
        None => inherited,
    }
}
fn hue(e: Element) -> u8 {
    rgb(e).map_or(0, nearest)
}
/// What is written about an element.
fn remark(e: Element) -> String {
    super::super::song::remark(&e.attr("comment").unwrap_or_default())
}
fn rgb(e: Element) -> Option<u32> {
    let hex = e.attr("color").unwrap_or_default();
    let hex = hex.trim().trim_start_matches('#');
    let digits = hex.get(..6).filter(|_| matches!(hex.len(), 6 | 8));
    digits.and_then(|h| u32::from_str_radix(h, 16).ok())
}

impl<'a> Read<'a> {
    fn project(&mut self, root: Element<'a>) -> Result<()> {
        if self.ours && self.zip.has(EXTRA) {
            let data = self.zip.read(EXTRA, MAX_TEXT)?;
            match serde_json::from_slice::<Exact>(&data) {
                Ok(x) => self.song.exact = Some(x),
                Err(_) => self
                    .report
                    .rough("The settings TrackCraft added are from another version"),
            }
        }
        self.index(root);
        self.time(root);
        self.clock = Clock::exact(&super::super::song::steps(
            &self.song.tempo,
            &mut Report::default(),
        ));
        if let Some(e) = root.child("Structure") {
            self.structure(e, None)?;
        }
        self.connect();
        if let Some(e) = root.child("Arrangement") {
            if let Some(lanes) = e.child("Lanes") {
                self.lanes(lanes, None, true, 0)?;
            }
            for m in e
                .children()
                .filter(|m| m.name().eq_ignore_ascii_case("markers"))
            {
                self.markers(m, unit_of(m, true));
            }
        }
        if let Some(e) = root.child("Scenes") {
            for (i, scene) in e.children().filter(|s| s.name() == "Scene").enumerate() {
                self.scene(i, scene)?;
            }
        }
        // What TrackCraft kept about each track and its clips.
        if let Some(x) = &self.song.exact {
            for strip in &mut self.song.strips {
                let Some(extra) = x.tracks.get(&strip.key) else {
                    continue;
                };
                if strip.clips.len() == extra.clips.len() {
                    for (p, c) in strip.clips.iter_mut().zip(&extra.clips) {
                        p.exact = Some(Box::new(c.clone()));
                    }
                    let ends = extra.tape.iter().flat_map(|t| &t.ends);
                    for (p, end) in strip.clips.iter_mut().zip(ends) {
                        p.end = Some(*end);
                    }
                }
                for (i, p) in &mut strip.slots {
                    let slots = extra.slots.as_ref();
                    let c = slots.and_then(|s| s.get(*i)?.as_ref());
                    p.exact = c.map(|c| Box::new(c.clone()));
                    if let Some(c) = c {
                        // Where the clip begins, ahead of where it plays from.
                        let entry = c.cue().entry as f64 / RATE as f64;
                        let beats = matches!(&p.body, Body::Notes(_))
                            || matches!(&p.body, Body::Audio(a) if a.beats)
                            || matches!(&p.body, Body::Events(_));
                        let notes = matches!(&p.body, Body::Notes(_));
                        let entry = if notes && self.clock.steps_aside() {
                            // At the tempo of the notes, from their beginning.
                            let all = (c.offset + c.cue().entry).max(1);
                            p.from * c.cue().entry as f64 / all as f64
                        } else if beats {
                            self.clock.beat(entry * RATE as f64)
                        } else {
                            entry
                        };
                        p.begin = Some(p.from - entry);
                    }
                }
                strip.extra = Some(extra.clone());
            }
        }
        Ok(())
    }
    /// Timelines that have names.
    fn index(&mut self, root: Element<'a>) {
        let mut open: Vec<Element<'a>> = vec![root];
        while let Some(e) = open.pop() {
            let content = matches!(
                e.name(),
                "Lanes" | "Notes" | "Clips" | "Warps" | "Audio" | "Points" | "Timeline"
            );
            if let Some(id) = e.attr("id").filter(|_| content) {
                self.lines.insert(id.into_owned(), e);
            }
            // Notes are many and never referred to.
            if e.name() != "Notes" {
                open.extend(e.children());
            }
        }
    }
    fn time(&mut self, root: Element<'a>) {
        let bpm = root
            .at("Transport/Tempo")
            .and_then(|t| t.number("value"))
            .filter(|b| *b > 0.)
            .unwrap_or(120.);
        let sign = |e: Element| {
            let n = e.number("numerator").unwrap_or(4.);
            let d = e.number("denominator").unwrap_or(4.);
            (n.clamp(1., 256.) as u32, d.clamp(1., 256.) as u32)
        };
        let meter = root.at("Transport/TimeSignature").map_or((4, 4), sign);
        self.song.tempo.push(Pace {
            beat: 0.,
            bpm,
            ramp: false,
        });
        self.song.meter.push((0., meter.0, meter.1));
        let Some(e) = root.child("Arrangement") else {
            return;
        };
        if let Some(points) = e.child("TempoAutomation") {
            if !unit_of(points, true) {
                self.report
                    .lost("Tempo automation, whose places are given in seconds");
            } else {
                for p in points.children().filter(|p| p.name() == "RealPoint") {
                    if let (Some(beat), Some(bpm)) = (p.number("time"), p.number("value")) {
                        self.song.tempo.push(Pace {
                            beat,
                            bpm,
                            ramp: p.attr("interpolation").is_some_and(|i| i == "linear"),
                        });
                    }
                }
            }
        }
        if let Some(points) = e.child("TimeSignatureAutomation") {
            for p in points
                .children()
                .filter(|p| p.name() == "TimeSignaturePoint")
            {
                if let Some(beat) = p.number("time") {
                    let (n, d) = sign(p);
                    self.song.meter.push((beat, n, d));
                }
            }
        }
    }
    fn markers(&mut self, e: Element<'a>, beats: bool) {
        for m in e.children().filter(|m| m.name() == "Marker").take(4096) {
            if let Some(at) = m.number("time") {
                let at = if beats {
                    at
                } else {
                    self.clock.beat(at * RATE as f64)
                };
                let name = m.attr("name").unwrap_or_default().into_owned();
                self.song.cues.push((at, name));
                let comment = remark(m);
                if !comment.is_empty() {
                    self.song.remarks.push((at, comment));
                }
            }
        }
    }

    // ------------------------------------------------------------ mixer

    /// The strips in an element, and those in groups. Depth is bounded by that
    /// of the document.
    fn structure(&mut self, e: Element<'a>, parent: Option<usize>) -> Result<()> {
        for t in e.children() {
            match t.name() {
                "Track" => {
                    let inner = t.children().filter(|c| c.name() == "Track");
                    let kind = t.attr("contentType").unwrap_or_default();
                    let group = inner.count() > 0 || kind.split_whitespace().any(|k| k == "tracks");
                    let channel = t.child("Channel");
                    let role = channel.and_then(|c| c.attr("role")).unwrap_or_default();
                    if role == "vca" {
                        self.report.lost(told!(
                            "VCA fader {attr:?}",
                            attr = t.attr("name").unwrap_or_default().into_owned()
                        ));
                        self.structure(t, parent)?;
                        continue;
                    }
                    let place = if role == "master" {
                        self.output(t, channel);
                        None
                    } else {
                        // Tracks lie in folders. A mix group is a channel that
                        // others play into, wherever they stand.
                        let bus = channel.is_some();
                        let role = match &*role {
                            _ if group && !self.grouped(t) => Role::Folder { bus },
                            "submix" => Role::Group,
                            "effect" => Role::Return,
                            _ => Role::Track,
                        };
                        let notes = kind.split_whitespace().any(|k| k == "notes")
                            && !kind.split_whitespace().any(|k| k == "audio");
                        self.strip(t, channel, role, notes, parent)?
                    };
                    self.structure(t, place.or(parent))?;
                }
                // Inside a track, this is the channel of that track.
                "Channel" if e.name() == "Structure" => {
                    if t.attr("role").is_some_and(|r| r == "master") {
                        self.output(t, Some(t));
                    } else {
                        self.strip(t, Some(t), Role::Return, false, parent)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    /// TrackCraft's own earlier files nest what plays into a group.
    fn grouped(&self, t: Element<'a>) -> bool {
        let key = t.attr("id").unwrap_or_default();
        self.song.exact.as_ref().is_some_and(|x| {
            let group = x.buses.contains_key(&*key) || x.groups.contains_key(&*key);
            group && x.folders.iter().all(|f| f.0 != key)
        })
    }
    fn output(&mut self, t: Element<'a>, channel: Option<Element<'a>>) {
        let Some(c) = channel else { return };
        self.master = c.attr("id").unwrap_or_default().into_owned();
        if let Some(v) = c.child("Volume") {
            let unit = v.attr("unit").unwrap_or_default();
            self.song.master = v.number("value").map(|x| linear(x, &unit));
        }
        let own = c.children().filter_map(|p| p.attr("id"));
        self.fixed.extend(own.map(|i| i.into_owned()));
        let devices = c.child("Devices").map_or(0, |d| d.children().count());
        if devices > 0 {
            self.report.lost(told!(
                "{devices} devices on {unwrap_or:?}. The master has no effects here",
                devices,
                unwrap_or = t.attr("name").unwrap_or("Master".into()).into_owned()
            ));
        }
    }
    fn strip(
        &mut self,
        t: Element<'a>,
        channel: Option<Element<'a>>,
        role: Role,
        notes: bool,
        parent: Option<usize>,
    ) -> Result<Option<usize>> {
        if self.song.strips.len() == MAX_STRIPS {
            self.report
                .lost(told!("Tracks after the first {MAX_STRIPS}", MAX_STRIPS));
            return Ok(None);
        }
        let at = self.song.strips.len();
        let name = clean(&t.attr("name").unwrap_or_default());
        let mut strip = Strip {
            key: t.attr("id").unwrap_or_default().into_owned(),
            role,
            inside: parent,
            color: rgb(t),
            off: t.flag("loaded") == Some(false),
            comment: remark(t),
            notes,
            ..Strip::new(name)
        };
        self.tracks.insert(strip.key.clone(), at);
        if let Some(c) = channel {
            if let Some(id) = c.attr("id") {
                self.channels.insert(id.into_owned(), at);
            }
            strip.solo = c.flag("solo").unwrap_or(false);
            let mut name = |e: Element, goal, scale| {
                if let Some(id) = e.attr("id") {
                    self.params.insert(id.into_owned(), (at, goal, scale));
                }
            };
            if let Some(e) = c.child("Volume") {
                let unit = e.attr("unit").unwrap_or_default();
                strip.volume = e.number("value").map_or(1., |v| linear(v, &unit).max(0.));
                name(e, Goal::Volume, Scale::Fader);
            }
            if let Some(e) = c.child("Pan") {
                let unit = e.attr("unit").unwrap_or_default();
                strip.pan = e.number("value").map_or(0., |v| sides(v, &unit));
                name(e, Goal::Pan, Scale::Pan);
            }
            if let Some(e) = c.child("Mute") {
                strip.mute = e.flag("value").unwrap_or(false);
                name(e, Goal::Mute, Scale::Switch);
            }
            for e in c.child("Sends").into_iter().flat_map(|s| s.children()) {
                let on = e.child("Enable").and_then(|x| x.flag("value"));
                let volume = e.child("Volume");
                let level = volume.and_then(|v| {
                    let unit = v.attr("unit").unwrap_or_default();
                    Some(linear(v.number("value")?, &unit))
                });
                if let Some(to) = e.attr("destination") {
                    let k = self.sends.len();
                    if let Some(id) = volume.and_then(|v| v.attr("id")) {
                        // The place of the destination is known later.
                        let goal = Goal::Send(k);
                        self.params
                            .insert(id.into_owned(), (at, goal, Scale::Fader));
                    }
                    let level = if on == Some(false) {
                        0.
                    } else {
                        level.unwrap_or(1.)
                    };
                    let pre = e.attr("type").is_some_and(|t| t == "pre");
                    self.sends.push((at, to.into_owned(), level, pre));
                }
                if e.child("Pan")
                    .and_then(|p| p.number("value"))
                    .is_some_and(|v| v != 0.5)
                {
                    self.report.lost("Panning of sends");
                }
            }
            for d in c.child("Devices").into_iter().flat_map(|d| d.children()) {
                self.device(at, &mut strip, d)?;
            }
        }
        let to = channel.and_then(|c| c.attr("destination"));
        self.outs.push((at, to.map(|t| t.into_owned()), parent));
        self.song.strips.push(strip);
        Ok(Some(at))
    }
    /// Outputs and sends, once every channel is known.
    fn connect(&mut self) {
        let mut wanted = vec![];
        for (at, to, parent) in std::mem::take(&mut self.outs) {
            let extra = self.song.exact.as_ref();
            let key = &self.song.strips[at].key;
            let off = extra.is_some_and(|x| {
                let track = x.tracks.get(key).map(|t| t.lane.routing.output);
                let bus = x.buses.get(key).map(|b| b.output);
                let away = |o| matches!(o, Some(Output::Off | Output::Port(_)));
                away(track) || away(bus)
            });
            let known = to.as_ref().and_then(|t| self.channels.get(t)).copied();
            let up = parent.filter(|p| *p != at);
            self.song.strips[at].out = match (known, &to) {
                (Some(i), _) if i != at => Out::Strip(i),
                (_, Some(t)) if *t == self.master => Out::Master,
                (_, None) if off => Out::Off,
                _ => up.map_or(Out::Master, Out::Strip),
            };
            if let Out::Strip(i) = self.song.strips[at].out {
                wanted.push(i);
            }
        }
        let sends = std::mem::take(&mut self.sends);
        let mut places = vec![None; sends.len()];
        for (k, (at, to, level, pre)) in sends.into_iter().enumerate() {
            if let Some(&i) = self.channels.get(&to) {
                self.song.strips[at].sends.push((i, level, pre));
                places[k] = Some(i);
                wanted.push(i);
            } else {
                let name = &self.song.strips[at].name;
                self.report
                    .lost(told!("A send of {name:?} to a channel that is not there", name));
            }
        }
        self.params.retain(|_, p| match p.1 {
            Goal::Send(k) => match places.get(k).copied().flatten() {
                Some(i) => {
                    p.1 = Goal::Send(i);
                    true
                }
                None => false,
            },
            _ => true,
        });
        // A track that others play into is a bus here.
        for i in wanted {
            if self.song.strips[i].role == Role::Track {
                self.song.strips[i].role = Role::Return;
            }
        }
    }

    fn device(&mut self, at: usize, strip: &mut Strip, d: Element<'a>) -> Result<()> {
        let name = ["deviceName", "name"].iter().find_map(|n| d.attr(n));
        let name = name.map_or("Device".into(), |n| clean(&n));
        let on = d
            .child("Enabled")
            .and_then(|e| e.flag("value"))
            .unwrap_or(true);
        let off = d.flag("loaded") == Some(false);
        let file = d
            .child("State")
            .filter(|s| s.flag("external") != Some(true));
        let file = file.and_then(|s| s.attr("path"));
        let mut state = || -> Result<Vec<u8>> {
            match &file {
                Some(f) => self.zip.read(f, MAX_STATE),
                None => Ok(vec![]),
            }
        };
        let params: Vec<Element> = d
            .child("Parameters")
            .into_iter()
            .flat_map(|p| p.children())
            .take(4096)
            .collect();
        let g = strip.gear.len();
        let id = d.attr("deviceID").unwrap_or_default();
        let own =
            Unit::of(&id).filter(|_| d.attr("deviceVendor").is_some_and(|v| v == rack::VENDOR));
        let what = match d.name() {
            _ if own.is_some() => {
                let unit = own.context("Missing device")?;
                let state = state().and_then(|b| Ok(serde_json::from_slice(&b)?));
                for (n, p) in params.iter().enumerate() {
                    let n = p.number("parameterID").map_or(n, |n| n.max(0.) as usize);
                    if let Some(id) = p.attr("id") {
                        let goal = Goal::Gear(g, n);
                        self.params
                            .insert(id.into_owned(), (at, goal, Scale::Range(0., 1.)));
                    }
                }
                match state {
                    Ok(state) => What::Own(unit, state),
                    Err(e) => {
                        self.report.lost(told!("The settings of {name:?}: {e:#}", name, e));
                        return Ok(());
                    }
                }
            }
            "ClapPlugin" | "Vst3Plugin" => {
                let vst = d.name() == "Vst3Plugin";
                let made = state().and_then(|b| match vst && !b.is_empty() {
                    true => preset::unpack(&b),
                    false => Ok(b),
                });
                let state = made.unwrap_or_else(|e| {
                    self.report
                        .lost(told!("The state of plug-in {name:?}: {e:#}", name, e));
                    vec![]
                });
                let extra = self.song.exact.as_ref();
                let bases = extra.and_then(|x| Some(&x.tracks.get(&strip.key)?.bases));
                let bases = bases.filter(|b| b.len() == params.len());
                let mut list = vec![];
                for (n, p) in params.iter().enumerate() {
                    let get = |n: &str| p.number(n);
                    let (min, max) = (get("min").unwrap_or(0.), get("max").unwrap_or(1.));
                    let flag = p.flag("value").map_or(0., |b| f64::from(u8::from(b)));
                    let max = max.max(min);
                    let value = get("value").unwrap_or(flag).clamp(min, max);
                    // The state may hold another value, which this one replaces.
                    // Only values that differ from the state are sent.
                    let other = if value > min { min } else { max };
                    let base = bases.map_or(other, |b| b[n].clamp(min, max));
                    if let Some(id) = p.attr("id") {
                        let goal = Goal::Gear(g, list.len());
                        self.params
                            .insert(id.into_owned(), (at, goal, Scale::Range(min, max)));
                    }
                    list.push(plugins::Param {
                        // Identifiers are written as signed numbers.
                        id: get("parameterID").unwrap_or(0.) as i64 as u32,
                        name: p.attr("name").unwrap_or_default().into_owned(),
                        min,
                        max,
                        steps: 0,
                        base,
                        value,
                        ..Default::default()
                    });
                }
                let id = match vst {
                    true => id.replace('-', "").to_ascii_uppercase(),
                    false => id.into_owned(),
                };
                let path = d.attr("comment").filter(|_| self.ours).map(|p| long(&p));
                let path = path.unwrap_or_else(|| {
                    let ext = if vst { "vst3" } else { "clap" };
                    PathBuf::from(format!("{}.{ext}", name.replace('/', "-")))
                });
                let keys = d.attr("deviceRole").is_some_and(|r| r == "instrument");
                let own = extra.and_then(|x| x.tracks.get(&strip.key)?.own.clone());
                match plugins::Plugin::received(path, id, name.clone(), list, &state, keys) {
                    Ok(p) => {
                        let exact = own.and_then(|own| own.with_state(&p));
                        What::Plugin(Box::new(exact.unwrap_or(p)))
                    }
                    Err(e) => {
                        self.report.lost(told!("Plug-in {name:?}: {e:#}", name, e));
                        What::Unknown
                    }
                }
            }
            "Equalizer" | "Compressor" | "NoiseGate" | "Limiter" => {
                self.known(at, strip, d, &name, on);
                return Ok(());
            }
            _ => What::Unknown,
        };
        strip.gear.push(Gear {
            name,
            on,
            off,
            what,
        });
        Ok(())
    }
    /// The devices that the format itself describes.
    fn known(&mut self, at: usize, strip: &mut Strip, d: Element<'a>, name: &str, on: bool) {
        use sound::Kind;
        // Element in the file, setting here, and how their units relate.
        type Map = &'static [(&'static str, &'static str, Unity)];
        const TIMES: Map = &[
            ("Threshold", "Threshold", Unity::Plain),
            ("Ratio", "Ratio", Unity::Ratio),
            ("Attack", "Attack", Unity::Time),
            ("Release", "Release", Unity::Time),
            ("OutputGain", "Makeup", Unity::Plain),
        ];
        const GATE: Map = &[
            ("Threshold", "Threshold", Unity::Plain),
            ("Range", "Range", Unity::Plain),
            ("Attack", "Attack", Unity::Time),
            ("Release", "Release", Unity::Time),
        ];
        const LIMIT: Map = &[
            ("Threshold", "Ceiling", Unity::Plain),
            ("InputGain", "Input", Unity::Plain),
            ("Release", "Release", Unity::Time),
        ];
        const LOW: Map = &[
            ("Freq", "Low freq", Unity::Plain),
            ("Gain", "Low gain", Unity::Plain),
            ("Q", "Low Q", Unity::Plain),
        ];
        const PEAK: Map = &[
            ("Freq", "Peak freq", Unity::Plain),
            ("Gain", "Peak gain", Unity::Plain),
            ("Q", "Peak Q", Unity::Plain),
        ];
        const HIGH: Map = &[
            ("Freq", "High freq", Unity::Plain),
            ("Gain", "High gain", Unity::Plain),
            ("Q", "High Q", Unity::Plain),
        ];
        const CUT: Map = &[("Freq", "Cutoff", Unity::Plain), ("Q", "Q", Unity::Plain)];
        const GAIN: Map = &[("InputGain", "Gain", Unity::Plain)];
        const OUT: Map = &[("OutputGain", "Gain", Unity::Plain)];
        let mut parts: Vec<(Element, Kind, Map, bool)> = vec![];
        match d.name() {
            "Compressor" => {
                parts.push((d, Kind::Gain, GAIN, true));
                parts.push((d, Kind::Compressor, TIMES, true));
            }
            "NoiseGate" => parts.push((d, Kind::Gate, GATE, true)),
            "Limiter" => {
                parts.push((d, Kind::Limiter, LIMIT, true));
                parts.push((d, Kind::Gain, OUT, true));
            }
            _ => {
                parts.push((d, Kind::Gain, GAIN, true));
                for b in d.children().filter(|b| b.name() == "Band").take(16) {
                    let on = b
                        .child("Enabled")
                        .and_then(|e| e.flag("value"))
                        .unwrap_or(true);
                    let (kind, map) = match b.attr("type").as_deref() {
                        Some("highPass") => (Kind::Highpass, CUT),
                        Some("lowPass") => (Kind::Lowpass, CUT),
                        Some("bandPass") => (Kind::Bandpass, CUT),
                        Some("lowShelf") => (Kind::Eq, LOW),
                        Some("highShelf") => (Kind::Eq, HIGH),
                        Some("bell") => (Kind::Eq, PEAK),
                        other => {
                            let what = other.unwrap_or("unknown").to_string();
                            self.report.lost(told!("A {what} band of {name:?}", what, name = own(name)));
                            continue;
                        }
                    };
                    parts.push((b, kind, map, on));
                }
                parts.push((d, Kind::Gain, OUT, true));
            }
        }
        for (e, kind, map, part_on) in parts {
            let mut settings = vec![];
            for (tag, setting, how) in map {
                if let Some(p) = e.child(tag) {
                    let unit = p.attr("unit").unwrap_or_default();
                    // Frequencies and qualities are linear by nature.
                    let unit = match *tag {
                        "Freq" | "Q" => "hertz".into(),
                        _ => unit,
                    };
                    if let Some(v) = p.number("value") {
                        settings.push((*setting, how.plain(v, &unit)));
                    }
                }
            }
            let gain = kind == Kind::Gain;
            if gain && settings.iter().all(|s| s.1.abs() < 1e-3) {
                continue;
            }
            let g = strip.gear.len();
            let specs = kind.specs();
            let mut places = vec![];
            for (tag, setting, how) in map {
                let Some(i) = specs.iter().position(|s| s.name == *setting) else {
                    continue;
                };
                if let Some(id) = e.child(tag).and_then(|p| p.attr("id")) {
                    let goal = Goal::Gear(g, places.len());
                    let scale = Scale::Module(kind, i, *how);
                    self.params.insert(id.into_owned(), (at, goal, scale));
                }
                places.push(i);
            }
            let module = rack::known(kind, &settings);
            strip.gear.push(Gear {
                name: name.into(),
                on: on && part_on,
                off: d.flag("loaded") == Some(false),
                what: What::Module(module, places),
            });
        }
        self.report.rough(told!(
            "{what} became TrackCraft modules, which sound similar",
            what = match d.name() {
                "Equalizer" => "Equalizers",
                "NoiseGate" => "Gates",
                "Limiter" => "Limiters",
                _ => "Compressors",
            }
        ));
    }

    // -------------------------------------------------------- timelines

    /// `beats` tells the unit of time in force.
    fn lanes(
        &mut self,
        e: Element<'a>,
        track: Option<usize>,
        beats: bool,
        depth: usize,
    ) -> Result<()> {
        ensure!(depth < 64, "The timelines of this file are nested too deep");
        let beats = unit_of(e, beats);
        let track = match e.attr("track") {
            Some(id) => self.tracks.get(&*id).copied(),
            None => track,
        };
        match e.name() {
            "Lanes" => {
                for c in e.children() {
                    self.lanes(c, track, beats, depth + 1)?;
                }
            }
            "Clips" => {
                for c in e.children().filter(|c| c.name() == "Clip") {
                    let Some(at) = track else {
                        // Master tracks have empty lists of clips.
                        self.report.lost("Clips on a track that is not there");
                        break;
                    };
                    let pieces = self.clip(c, beats, false, depth + 1)?;
                    self.song.strips[at].clips.extend(pieces);
                }
            }
            "Points" => {
                if let Some((at, line)) = self.points(e, beats)? {
                    if track.is_none_or(|t| t == at) {
                        self.song.strips[at].lines.push(line);
                    }
                }
            }
            "Notes" | "Audio" | "Warps" => {
                // Content without a clip plays from the start of the song.
                if let (Some(at), Some((body, _))) = (track, self.body(e, beats, depth + 1)?) {
                    let len = match &body {
                        Body::Notes(n) => n.iter().map(|n| n.at + n.len).fold(0., f64::max),
                        Body::Audio(a) => a.warp.last().map_or(0., |w| w.0),
                        Body::Events(_) => 0.,
                    };
                    let len = match &body {
                        Body::Audio(a) if a.warp.is_empty() => {
                            let seconds = e.number("duration").unwrap_or(0.);
                            self.clock.beat(seconds * RATE as f64)
                        }
                        _ => len,
                    };
                    if len > 0. {
                        self.song.strips[at].clips.push(Piece::new(0., len, body));
                    }
                }
            }
            "markers" | "Markers" => self.markers(e, beats),
            "Video" => self.report.lost("Video"),
            _ => {}
        }
        Ok(())
    }
    /// Automation of a parameter, with the strip it belongs to.
    fn points(&mut self, e: Element<'a>, beats: bool) -> Result<Option<(usize, Line)>> {
        let beats = unit_of(e, beats);
        let Some(target) = e.child("Target") else {
            return Ok(None);
        };
        let Some(id) = target.attr("parameter") else {
            let what = target.attr("expression").unwrap_or_default().into_owned();
            self.report
                .lost(told!("MIDI automation on tracks ({what})", what));
            return Ok(None);
        };
        let Some((at, goal, scale)) = self.params.get(&*id).copied() else {
            self.report.lost(match self.fixed.iter().any(|f| *f == id) {
                true => "Automation of the master, whose level stands still here",
                false => "Automation of a parameter that the file does not describe",
            });
            return Ok(None);
        };
        let unit = e.attr("unit").unwrap_or_default().into_owned();
        let mut points = vec![];
        for p in e.children() {
            let Some(time) = p.number("time") else {
                continue;
            };
            let time = if beats {
                time
            } else {
                self.clock.beat(time * RATE as f64)
            };
            let flag = p.flag("value").map(|b| f64::from(u8::from(b)));
            let value = match p.name() {
                "BoolPoint" => flag,
                "RealPoint" | "IntegerPoint" | "EnumPoint" => p.number("value"),
                _ => None,
            };
            if let Some(v) = value {
                let line = p.attr("interpolation").is_some_and(|i| i == "linear");
                let shape = if line { Shape::Linear } else { Shape::Hold };
                points.push((time, scale.norm(v, &unit), shape));
            }
        }
        Ok(Some((at, Line { goal, points })))
    }

    /// Clips of a list as pieces, one for each stretch of content that plays in
    /// one go. In a slot, a loop stays a loop.
    fn clip(
        &mut self,
        e: Element<'a>,
        beats: bool,
        slot: bool,
        depth: usize,
    ) -> Result<Vec<Piece>> {
        ensure!(depth < 64, "The timelines of this file are nested too deep");
        self.clips += 1;
        if self.clips > MAX_CLIPS {
            self.report
                .lost(told!("Clips after the first {MAX_CLIPS}", MAX_CLIPS));
            return Ok(vec![]);
        }
        let get = |n: &str| e.number(n);
        let mut time = get("time").unwrap_or(0.);
        // Units: that of the parent, that of the content, and of the fades.
        let inside = match e.attr("contentTimeUnit").as_deref() {
            Some("seconds") => false,
            Some(_) => true,
            None => beats,
        };
        let mut from = get("playStart").unwrap_or(0.);
        let stop = get("playStop");
        let cycle = get("loopStart").zip(get("loopEnd")).filter(|(a, b)| b > a);
        // A place on the parent timeline in beats, and lengths from there on.
        let clock = self.clock.clone();
        let beat = |t: f64, beats: bool| {
            if beats {
                t
            } else {
                clock.beat(t * RATE as f64)
            }
        };
        let after = |at: f64, len: f64, beats: bool| match beats {
            true => len,
            false => clock.beat(clock.frame(at) + len * RATE as f64) - at,
        };
        let content = e.children().next().or_else(|| {
            let id = e.attr("reference")?;
            self.lines.get(&*id).copied()
        });
        let name = e.attr("name").unwrap_or_default().into_owned();
        let Some(content) = content else {
            if !name.is_empty() {
                self.report.lost(told!("Clip {name:?}, which is empty", name));
            }
            return Ok(vec![]);
        };
        let fades = !matches!(e.attr("fadeTimeUnit").as_deref(), Some("seconds"))
            && (e.attr("fadeTimeUnit").is_some() || beats);
        let (mut fade_in, fade_out) = (get("fadeInTime").unwrap_or(0.), get("fadeOutTime"));
        let fade_out = fade_out.unwrap_or(0.).abs();
        if fade_in < 0. && !slot {
            // A crossfade begins ahead of the clip.
            fade_in = -fade_in;
            let start = beat(time, beats);
            let lead = after(start, fade_in, fades).min(start);
            time = if beats {
                start - lead
            } else {
                clock.frame(start - lead) / RATE as f64
            };
            from -= if inside {
                lead
            } else {
                (clock.frame(start) - clock.frame(start - lead)) / RATE as f64
            };
        }
        let at = beat(time, beats);
        let len = match get("duration") {
            Some(d) => after(at, d, beats),
            None => after(at, stop.unwrap_or(from) - from, inside),
        };
        if len <= 0. || !len.is_finite() || at < 0. && !slot {
            self.report
                .lost(told!("Clip {name:?}, which has no place in the song", name));
            return Ok(vec![]);
        }
        let mut shell = Piece::new(at, len, Body::Notes(Arc::new(vec![])));
        shell.name.clone_from(&name);
        shell.color = hue(e);
        shell.silent = e.flag("enable") == Some(false);
        shell.comment = remark(e);
        shell.fades = (after(at, fade_in, fades), after(at, fade_out, fades));
        (shell.from, shell.cycle, shell.stop) = (from, cycle, stop);
        let lone = |tag: &str| {
            let mut c = content.children().filter(|c| c.name() == tag);
            c.next()
                .filter(|_| c.next().is_none() && content.name() == "Lanes")
        };
        let list = match content.name() {
            "Clips" => Some(content),
            _ => lone("Clips"),
        };
        if let Some(list) = list {
            // Level, pan and automation of all of it lie beside the list.
            let mut over = Sound {
                gain: 1.,
                ..Sound::default()
            };
            let beside = content.children().filter(|c| c.name() == "Points");
            for p in beside.filter(|_| content.name() == "Lanes") {
                let what = p.child("Target").and_then(|t| t.attr("expression"));
                match what {
                    Some(what) => self.shade(p, &what, &mut over),
                    None => {
                        if let Some((_, line)) = self.points(p, inside)? {
                            shell.lines.push(line);
                        }
                    }
                }
            }
            return self.events(shell, list, unit_of(list, inside), slot, depth, over);
        }
        match self.body(content, inside, depth + 1)? {
            Some((body, lines)) => {
                (shell.body, shell.lines) = (body, lines);
                Ok(vec![shell])
            }
            None => Ok(vec![]),
        }
    }
    /// A clip whose content is a list of further clips.
    fn events(
        &mut self,
        mut shell: Piece,
        list: Element<'a>,
        beats: bool,
        slot: bool,
        depth: usize,
        over: Sound,
    ) -> Result<Vec<Piece>> {
        let mut inner: Vec<Piece> = vec![];
        for c in list.children().filter(|c| c.name() == "Clip") {
            inner.extend(self.clip(c, true, false, depth + 1)?);
        }
        if !beats {
            self.report
                .rough("Clips inside clips that count in seconds were taken as beats");
        }
        let audio = |p: &Piece| matches!(p.body, Body::Audio(_));
        let one = |p: &Piece| {
            // A lone clip that fills this one is that clip.
            p.at <= shell.from + 1e-6 && p.at + p.len >= shell.from + shell.len - 1e-3
        };
        let simple = inner.len() == 1
            && inner.iter().all(one)
            && shell.cycle.is_none()
            && shell.lines.is_empty()
            && over == Sound { gain: 1., ..Sound::default() }
            && self.song.exact.is_none();
        if !inner.is_empty() && inner.iter().all(audio) && !simple {
            let mut list = vec![];
            for p in inner {
                let (rounds, whole) = p.unrolled();
                self.pairs = self.pairs.saturating_add(rounds.len());
                self.clips = self.clips.saturating_add(rounds.len());
                if self.clips > MAX_CLIPS || !whole {
                    self.report
                        .lost(told!("Clips after the first {MAX_CLIPS}", MAX_CLIPS));
                }
                if self.clips > MAX_CLIPS {
                    break;
                }
                list.extend(rounds);
            }
            // Lines of parameters belong to the clip around them.
            if list.iter().any(|p| !p.lines.is_empty()) {
                self.report
                    .lost("Automation of devices inside clips that lie in others");
                list.iter_mut().for_each(|p| p.lines.clear());
            }
            shell.body = Body::Events(Box::new(Inner { over, list }));
            return Ok(vec![shell]);
        }
        // The content of an inner clip that sounds at a moment of the list.
        let clock = self.clock.clone();
        let cut = |p: &Piece, lo: f64, near: f64| -> f64 {
            let skip = lo - p.at;
            match &p.body {
                Body::Audio(a) if !a.beats => {
                    let frames = clock.frame(near + skip) - clock.frame(near);
                    p.from + frames / RATE as f64
                }
                _ => p.from + skip,
            }
        };
        if slot {
            let hi = shell.cycle.map(|c| c.1).or(shell.stop);
            let hi = hi.unwrap_or(shell.from + shell.len);
            let lo = shell.cycle.map_or(shell.from, |c| c.0.min(shell.from));
            let whole = |p: &Piece| p.at <= lo + 1e-6 && p.at + p.len >= hi - 1e-3;
            let best = inner.iter().find(|p| whole(p) && p.cycle.is_none());
            let Some(p) = best.or_else(|| {
                let shown = |p: &Piece| (p.at + p.len).min(hi) - p.at.max(lo);
                inner.iter().max_by(|a, b| shown(a).total_cmp(&shown(b)))
            }) else {
                return Ok(vec![]);
            };
            if inner.len() > 1 {
                self.report.rough(
                    "Launcher clips made of several pieces keep the longest one. Consolidate \
                     them first to keep all",
                );
            }
            let mut out = p.clone();
            let moved = |t: f64| cut(p, t.max(p.at), 0.);
            out.from = moved(shell.from);
            out.cycle = shell.cycle.map(|(a, b)| (moved(a), moved(b)));
            out.stop = shell.stop.map(moved);
            out.at = shell.at;
            out.len = shell.len;
            if out.name.is_empty() || !shell.name.is_empty() {
                out.name = shell.name;
            }
            out.color = shell.color;
            out.silent |= shell.silent;
            if out.comment.is_empty() {
                out.comment.clone_from(&shell.comment);
            }
            return Ok(vec![out]);
        }
        let flat: Vec<Piece> = inner.iter().flat_map(|p| p.unrolled().0).collect();
        let mut out = vec![];
        let (rounds, _) = shell.unrolled();
        let last = rounds.len().saturating_sub(1);
        self.pairs = self.pairs.saturating_add(rounds.len() * flat.len());
        ensure!(
            self.pairs <= 20_000_000,
            "This project nests too many clips in each other"
        );
        for (i, r) in rounds.iter().enumerate() {
            for p in &flat {
                let lo = p.at.max(r.from);
                let hi = (p.at + p.len).min(r.from + r.len);
                if hi - lo < 1e-6 {
                    continue;
                }
                self.clips += 1;
                if self.clips > MAX_CLIPS {
                    self.report
                        .lost(told!("Clips after the first {MAX_CLIPS}", MAX_CLIPS));
                    return Ok(out);
                }
                let mut q = p.clone();
                q.at = r.at + lo - r.from;
                q.len = hi - lo;
                q.from = cut(p, lo, q.at);
                q.silent |= r.silent;
                q.color = r.color;
                if !r.name.is_empty() {
                    q.name.clone_from(&r.name);
                }
                // The outer clip fades at its ends, the inner one at its own.
                q.fades.0 = if lo > p.at + 1e-9 { 0. } else { p.fades.0 };
                q.fades.1 = if hi < p.at + p.len - 1e-9 {
                    0.
                } else {
                    p.fades.1
                };
                if i == 0 && (lo - r.from).abs() < 1e-9 {
                    q.fades.0 = q.fades.0.max(r.fades.0);
                }
                if i == last && (hi - r.from - r.len).abs() < 1e-9 {
                    q.fades.1 = q.fades.1.max(r.fades.1);
                }
                out.push(q);
            }
        }
        Ok(out)
    }

    /// Notes or audio with the automation next to them. None for anything that
    /// cannot be played here.
    fn body(
        &mut self,
        e: Element<'a>,
        beats: bool,
        depth: usize,
    ) -> Result<Option<(Body, Vec<Line>)>> {
        ensure!(depth < 64, "The timelines of this file are nested too deep");
        match e.name() {
            "Notes" => Ok(Some((Body::Notes(Arc::new(self.notes(e, beats)?)), vec![]))),
            "Audio" => {
                let Some(file) = self.file(e) else {
                    return Ok(None);
                };
                let sound = Sound {
                    file,
                    beats,
                    gain: 1.,
                    ..Sound::default()
                };
                Ok(Some((Body::Audio(Box::new(sound)), vec![])))
            }
            "Warps" => {
                let own = unit_of(e, beats);
                let Some(audio) = e.child("Audio") else {
                    self.report.lost("Warped content that is not audio");
                    return Ok(None);
                };
                let Some(file) = self.file(audio) else {
                    return Ok(None);
                };
                ensure!(
                    e.attr("contentTimeUnit").is_none_or(|u| u == "seconds"),
                    "Audio warped in beats cannot be read"
                );
                let points = e.children().filter(|w| w.name() == "Warp");
                let points = points.filter_map(|w| w.number("time").zip(w.number("contentTime")));
                let mut warp: Vec<_> = points.take(elastic::MAX_ANCHORS + 1).collect();
                if warp.len() > elastic::MAX_ANCHORS {
                    warp.pop();
                    self.report.lost(told!(
                        "Warp markers of {file:?} after the first {what}",
                        file,
                        what = elastic::MAX_ANCHORS
                    ));
                }
                let algorithm = audio.attr("algorithm").unwrap_or_default().to_lowercase();
                let has = |words: &[&str]| words.iter().any(|w| algorithm.contains(w));
                let mode = match () {
                    _ if has(&["repitch", "re-pitch", "raw", "vari", "tape"]) => Mode::Raw,
                    _ if has(&["slice", "beats"]) => Mode::Slice,
                    _ if algorithm == "grain" => Mode::Grain,
                    _ if algorithm == "mix" => Mode::Mix,
                    _ if algorithm == "voice" => Mode::Voice,
                    _ if algorithm == "light" => Mode::Light,
                    _ if algorithm == "cycle" => Mode::Cycle,
                    _ if algorithm == "hits" => Mode::Hits,
                    _ => Mode::Stretch,
                };
                let sound = Sound {
                    file,
                    beats: own,
                    warp,
                    style: Some(Style {
                        mode,
                        ..Style::fresh()
                    }),
                    gain: 1.,
                    ..Sound::default()
                };
                if sound.warp.len() < 2 {
                    self.report.lost("A warped clip without two warp points");
                    return Ok(None);
                }
                Ok(Some((Body::Audio(Box::new(sound)), vec![])))
            }
            "Lanes" => {
                let beats = unit_of(e, beats);
                let mut found: Option<(Body, Vec<Line>)> = None;
                let mut lines = vec![];
                for c in e.children() {
                    if c.name() == "Points" {
                        continue;
                    }
                    if let Some(b) = self.body(c, beats, depth + 1)? {
                        match found {
                            None => found = Some(b),
                            Some(_) => self.report.lost("Second layers of clips that hold several"),
                        }
                    }
                }
                let Some((mut body, more)) = found else {
                    return Ok(None);
                };
                lines.extend(more);
                for p in e.children().filter(|c| c.name() == "Points") {
                    let target = p.child("Target");
                    let what = target.and_then(|t| t.attr("expression"));
                    match (what, &mut body) {
                        (Some(what), Body::Audio(a)) => self.shade(p, &what, a),
                        (Some(what), _) => {
                            self.report
                                .lost(told!("MIDI automation in clips of notes ({what})", what = own(&what)));
                        }
                        (None, _) => {
                            if let Some((_, line)) = self.points(p, true)? {
                                lines.push(line);
                            }
                        }
                    }
                }
                Ok(Some((body, lines)))
            }
            "Clips" => {
                self.report.lost("Lists of clips inside a layer of a clip");
                Ok(None)
            }
            "Video" => {
                self.report.lost("Video");
                Ok(None)
            }
            "Points" => {
                self.report.lost("Clips that hold nothing but automation");
                Ok(None)
            }
            other => {
                self.report.lost(told!("Content of the kind {other:?}", other = own(other)));
                Ok(None)
            }
        }
    }
    fn file(&mut self, audio: Element<'a>) -> Option<String> {
        let f = audio.child("File")?;
        let path = f.attr("path")?.into_owned();
        let outside = f.flag("external") == Some(true);
        if outside || !self.zip.has(&path) {
            let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
            let why = match outside {
                true => "Audio lies outside of the archive. Export with the audio included",
                false => "Audio is missing from the archive",
            };
            self.report.of(Fate::Dropped, why, name);
            return None;
        }
        Some(path)
    }
    /// Level, place and pitch of audio inside its clip.
    fn shade(&mut self, e: Element<'a>, what: &str, a: &mut Sound) {
        let unit = e.attr("unit").unwrap_or_default();
        let mut points: Vec<(f64, f64)> = e
            .children()
            .filter_map(|p| p.number("time").zip(p.number("value")))
            .take(level::MAX_POINTS + 1)
            .collect();
        if points.len() > level::MAX_POINTS {
            points.pop();
            self.report.lost(told!(
                "Points of a line of {what} after the first {with}",
                what = known(what),
                with = level::MAX_POINTS
            ));
        }
        let one = points.len() == 1 || points.windows(2).all(|w| w[0].1 == w[1].1);
        let Some(first) = points.first().map(|p| p.1) else {
            return;
        };
        match what {
            "gain" if one => a.gain = linear(first, &unit),
            "gain" => a.swell = points.iter().map(|p| (p.0, linear(p.1, &unit))).collect(),
            "pan" => {
                a.pan = sides(first, &unit);
                if !one {
                    a.sweep = points.iter().map(|p| (p.0, sides(p.1, &unit))).collect();
                }
            }
            "transpose" if one => a.cents = first * 100.,
            "transpose" => a.bend = points.iter().map(|p| (p.0, p.1 * 100.)).collect(),
            other => self
                .report
                .lost(told!("Expression of audio clips ({other})", other = own(other))),
        }
    }
    fn notes(&mut self, e: Element<'a>, beats: bool) -> Result<Vec<Tone>> {
        let beats = unit_of(e, beats);
        if !beats {
            self.report
                .rough("Notes that count in seconds were placed at the first tempo");
        }
        let clock = self.clock.clone();
        let scale = |t: f64| {
            if beats {
                t
            } else {
                clock.beat(t * RATE as f64)
            }
        };
        let mut out = vec![];
        for n in e.children().filter(|n| n.name() == "Note") {
            let (Some(at), Some(len), Some(key)) =
                (n.number("time"), n.number("duration"), n.number("key"))
            else {
                continue;
            };
            if !(0. ..128.).contains(&key) || len <= 0. {
                continue;
            }
            self.tones += 1;
            ensure!(self.tones <= MAX_TONES, "This project has too many notes");
            let velocity = n.number("vel").unwrap_or(0.8);
            let mut tone = Tone {
                at: scale(at),
                len: scale(at + len) - scale(at),
                key: key as u8,
                velocity: (velocity * 127.).round().clamp(1., 127.) as u8,
                channel: n.number("channel").map_or(0, |c| c.clamp(0., 15.) as u8),
                expression: Default::default(),
                ops: Default::default(),
            };
            if let Some(rel) = n.number("rel") {
                // Many programs write a fixed one, or the velocity again.
                if (rel - velocity).abs() > 1e-6 && rel != 0.5 && rel != 0. {
                    let speed = (rel * 127.).round().clamp(1., 127.) as u8;
                    tone.expression.lift = Some(speed);
                }
            }
            let mut lines = vec![];
            for c in n.children() {
                match c.name() {
                    "Points" => lines.extend(self.touch(c, len)),
                    "Lanes" => {
                        for p in c.children().filter(|p| p.name() == "Points") {
                            lines.extend(self.touch(p, len));
                        }
                    }
                    _ => {}
                }
            }
            for (lane, points) in &mut lines {
                // A note that stays off its key by whole steps is another key.
                let still = points.iter().all(|p| p.1 == points[0].1);
                let first = f64::from(points[0].1);
                if *lane == expression::Lane::Pitch && still && !self.ours && first.abs() > 200. {
                    let steps = (first / 100.).round();
                    let key = f64::from(tone.key) + steps;
                    if (0. ..128.).contains(&key) {
                        tone.key = key as u8;
                        points.iter_mut().for_each(|p| p.1 -= steps as i16 * 100);
                    }
                }
            }
            express(&mut tone.expression, lines);
            out.push(tone);
        }
        out.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
        Ok(out)
    }
    /// What one note does over its length, in the units of the lane.
    fn touch(
        &mut self,
        e: Element<'a>,
        len: f64,
    ) -> Option<(expression::Lane, Vec<expression::Point>)> {
        use expression::Lane;
        let what = e.child("Target").and_then(|t| t.attr("expression"));
        let what = what.unwrap_or_default();
        let lane = match &*what {
            "transpose" => Lane::Pitch,
            "pressure" | "polyPressure" | "channelPressure" => Lane::Pressure,
            "timbre" => Lane::Timbre,
            "gain" => Lane::Gain,
            "pan" => Lane::Pan,
            other => {
                let other = other.to_string();
                self.report.lost(told!("Expression of notes ({other})", other));
                return None;
            }
        };
        let unit = e.attr("unit").unwrap_or_default();
        let value = |v: f64| match lane {
            Lane::Pitch => v * 100.,
            Lane::Pressure | Lane::Gain => linear(v, &unit) * 1000.,
            Lane::Timbre | Lane::Pan => sides(v, &unit) * 1000.,
        };
        let points = e.children().filter_map(|p| {
            let (at, v) = p.number("time").zip(p.number("value"))?;
            // Several programs leave this out, and mean a line.
            let line = p.attr("interpolation").is_none_or(|i| i != "hold");
            (at.is_finite() && v.is_finite()).then(|| (at, value(v), line))
        });
        let points: Vec<(f64, f64, bool)> = points.take(4096).collect();
        let mut out: Vec<expression::Point> = vec![];
        let mut put = |at: f64, v: f64| {
            let at = (at / len * f64::from(LIFE)).round();
            out.push((at.clamp(0., f64::from(LIFE)) as u16, lane.fit(v as f32)));
        };
        for (i, &(at, v, line)) in points.iter().enumerate() {
            // What comes after the release is not played.
            if at > len * (1. + 1e-9) {
                break;
            }
            put(at, v);
            let Some(&(next, to, _)) = points.get(i + 1).filter(|n| n.0 > at) else {
                continue;
            };
            match line {
                // Held until the next one.
                false => put((next - len / f64::from(LIFE)).max(at).min(len), v),
                true if next > len => put(len, v + (to - v) * (len - at) / (next - at)),
                true => {}
            }
        }
        (!out.is_empty()).then_some((lane, out))
    }
    fn scene(&mut self, i: usize, e: Element<'a>) -> Result<()> {
        if i >= launcher::MAX_SCENES {
            self.report
                .lost(told!("Scenes after the first {what}", what = launcher::MAX_SCENES));
            return Ok(());
        }
        self.song.scenes.push(Scene {
            name: match e.attr("name") {
                Some(n) if !n.trim().is_empty() => clean(&n),
                _ => String::new(),
            },
            color: hue(e),
            comment: remark(e),
            follow: None,
        });
        // Usually one list of slots, but a scene may have a single one.
        let mut open: Vec<(Element<'a>, bool)> =
            e.children().map(|c| (c, unit_of(c, true))).collect();
        while let Some((e, beats)) = open.pop() {
            match e.name() {
                "Lanes" => open.extend(e.children().map(|c| (c, unit_of(c, beats)))),
                "ClipSlot" => {
                    let Some(clip) = e.child("Clip") else {
                        continue;
                    };
                    let id = e.attr("track").unwrap_or_default();
                    let Some(&at) = self.tracks.get(&*id) else {
                        self.report
                            .lost("Launcher clips of a track that is not there");
                        continue;
                    };
                    let pieces = self.clip(clip, beats, true, 0)?;
                    if let Some(p) = pieces.into_iter().next() {
                        self.song.strips[at].slots.push((i, p));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
