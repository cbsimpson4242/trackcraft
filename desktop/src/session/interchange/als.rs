// SPDX-License-Identifier: GPL-3.0-or-later
//! Sets of another program with the ending .als: XML in a gzip file, as its
//! versions 9 to 12 write them. There is no public description of the format,
//! so this reads what is commonly known of it and is offered as an experiment.
//! Anything not found is reported, not guessed.
//!
//! Sets only name their audio. It is looked for below the folder of the set,
//! and nowhere else.
use crate::lang::own;
use super::{
    super::{elastic, level, *},
    inflate::gunzip,
    nearest,
    song::{clean, Body, Builder, Goal, Line, Out, Pace, Piece, Role, Song, Sound, Strip, Tone},
    xml::{Document, Element},
    Fate, Report, MAX_TEXT,
};
use crate::audio::automation::Shape;
use launcher::Scene;
use std::collections::HashMap;
use stretch::{Mode, Progress, Style};

const MAX_FILES: usize = 200_000;
const MAX_CLIPS: usize = 100_000;
/// Events before the song starts carry the first value.
const BEFORE: f64 = -1e6;

fn value<'a>(e: Element<'a>, path: &str) -> Option<std::borrow::Cow<'a, str>> {
    e.at(path)?.attr("Value")
}
fn number(e: Element, path: &str) -> Option<f64> {
    e.at(path)?.number("Value")
}
fn flag(e: Element, path: &str) -> Option<bool> {
    e.at(path)?.flag("Value")
}

/// The colours of that program, by number, as close as the launcher's palette comes.
fn color(e: Element) -> u8 {
    rgb(e).map_or(0, nearest)
}
fn rgb(e: Element) -> Option<u32> {
    const FIRST: [u32; 14] = [
        0xFF94A6, 0xFFA529, 0xCC9927, 0xF7F47C, 0xBFFB00, 0x1AFF2F, 0x25FFA8, 0x5CFFE8, 0x8BC5FF,
        0x5480E4, 0x92A7FF, 0xD86CE4, 0xE553A0, 0xFFFFFF,
    ];
    let n = number(e, "Color").or(number(e, "ColorIndex"));
    n.filter(|n| *n >= 0.)
        .map(|n| FIRST[n as usize % FIRST.len()])
}

struct Read<'a> {
    song: Song,
    /// Automation targets by number.
    targets: HashMap<i64, (usize, Goal, f64, f64)>,
    tempo: Option<i64>,
    meter: Option<i64>,
    /// Places of tracks by their number in the set.
    ids: HashMap<i64, usize>,
    groups: Vec<(usize, i64)>,
    /// Outputs that go somewhere else, by track.
    outs: Vec<(usize, String)>,
    /// Return tracks in order.
    returns: Vec<usize>,
    clips: usize,
    report: &'a mut Report,
}

/// Read a set. The project's audio has to lie below its folder.
pub fn read(path: &Path, progress: &Progress, report: &mut Report) -> Result<(Session, String)> {
    ensure!(path.is_file(), "Select a regular .als file");
    let data = gunzip(BufReader::new(File::open(path)?), MAX_TEXT)
        .context("This .als file cannot be read")?;
    let doc = Document::parse(data).context("This .als file cannot be read")?;
    let root = doc.root();
    ensure!(root.name() == "Ableton", "This .als file holds something else than a set");
    let set = root.child("LiveSet").context("This set is empty")?;
    let note = "Reading .als files is experimental. Check the result against the original";
    report.rough(note);
    let mut read = Read {
        song: Song::default(),
        targets: HashMap::new(),
        tempo: None,
        meter: None,
        ids: HashMap::new(),
        groups: vec![],
        outs: vec![],
        returns: vec![],
        clips: 0,
        report,
    };
    read.set(set)?;
    let Read { song, report, .. } = read;
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty());
    let folder = std::fs::canonicalize(folder.unwrap_or(Path::new(".")))?;
    let mut index: Option<HashMap<String, Vec<PathBuf>>> = None;
    let mut known: HashMap<String, Arc<Media>> = HashMap::new();
    let mut fetch = |name: &str| -> Result<Arc<Media>> {
        if let Some(m) = known.get(name) {
            return Ok(m.clone());
        }
        let file = find(&folder, name, &mut index)?;
        let done = decode::decode(&file, Default::default(), progress)?;
        let media = done.parts[0].media.clone();
        known.insert(name.into(), media.clone());
        Ok(media)
    };
    let s = Builder {
        fetch: &mut fetch,
        progress,
        report,
        pieces: 0,
    }
    .build(song)?;
    Ok((s, String::new()))
}

/// The file a sample reference means: at its place below the folder, or else
/// the only one of its name there.
fn find(
    folder: &Path,
    name: &str,
    index: &mut Option<HashMap<String, Vec<PathBuf>>>,
) -> Result<PathBuf> {
    let missing = "it is not in the folder of the set. Let its own program gather all files there first";
    let below = |p: &Path| -> Option<PathBuf> {
        let real = std::fs::canonicalize(p).ok()?;
        (real.starts_with(folder) && real.is_file()).then_some(real)
    };
    if let Some(p) = super::zip::inside(name)
        .ok()
        .and_then(|n| below(&folder.join(n)))
    {
        return Ok(p);
    }
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    ensure!(!last.is_empty() && last != "..", missing);
    let index = index.get_or_insert_with(|| {
        let mut all: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let mut open = vec![(folder.to_owned(), 0)];
        let mut count = 0;
        while let Some((dir, depth)) = open.pop() {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                count += 1;
                if count > MAX_FILES {
                    return all;
                }
                // Links are not followed.
                match e.file_type() {
                    Ok(t) if t.is_dir() && depth < 8 => open.push((e.path(), depth + 1)),
                    Ok(t) if t.is_file() => {
                        let name = e.file_name().to_string_lossy().into_owned();
                        all.entry(name).or_default().push(e.path());
                    }
                    _ => {}
                }
            }
        }
        all
    });
    match index.get(last).map(Vec::as_slice) {
        Some([one]) => below(one).context(missing),
        Some(_) => bail!("there are several files of this name below the folder of the set"),
        None => bail!("{missing}", missing),
    }
}

impl<'a> Read<'a> {
    fn set(&mut self, set: Element<'a>) -> Result<()> {
        let tracks = set.child("Tracks");
        for t in tracks.into_iter().flat_map(|t| t.children()) {
            let role = match t.name() {
                "MidiTrack" | "AudioTrack" => Role::Track,
                "GroupTrack" => Role::Folder { bus: true },
                "ReturnTrack" => Role::Return,
                other => {
                    self.report.lost(told!("A track of the kind {other:?}", other = own(other)));
                    continue;
                }
            };
            self.track(t, role);
        }
        // Sends name returns by number, and those are all known now.
        for strip in &mut self.song.strips {
            strip
                .sends
                .retain_mut(|s| match self.returns.get(usize::MAX - s.0) {
                    Some(at) => {
                        s.0 = *at;
                        true
                    }
                    None => false,
                });
        }
        // Later versions say main where earlier ones said master.
        let main = set.child("MainTrack").or(set.child("MasterTrack"));
        if let Some(m) = main {
            self.main(m);
        }
        for (at, group) in std::mem::take(&mut self.groups) {
            if let Some(&g) = self.ids.get(&group) {
                self.song.strips[at].out = Out::Strip(g);
                // Groups come ahead of what lies in them.
                self.song.strips[at].inside = Some(g).filter(|g| *g < at);
            }
        }
        let scenes = set.child("Scenes").or(set.child("SceneNames"));
        for s in scenes.into_iter().flat_map(|s| s.children()) {
            let name = value(s, "Name").or(s.attr("Value")).unwrap_or_default();
            let name = match name.trim() {
                "" => String::new(),
                n => clean(n),
            };
            let color = color(s);
            if self.song.scenes.len() < launcher::MAX_SCENES {
                self.song.scenes.push(Scene {
                    name,
                    color,
                    ..Default::default()
                });
            } else {
                self.report
                    .lost(told!("Scenes after the first {what}", what = launcher::MAX_SCENES));
            }
        }
        let locators = set.at("Locators/Locators");
        for l in locators.into_iter().flat_map(|l| l.children()) {
            if let Some(at) = number(l, "Time") {
                let name = value(l, "Name").unwrap_or_default().into_owned();
                self.song.cues.push((at, name));
            }
        }
        // Everything has its number now, so curves can find what they move.
        for t in tracks.into_iter().flat_map(|t| t.children()).chain(main) {
            self.curves(t);
        }
        for t in tracks.into_iter().flat_map(|t| t.children()) {
            if matches!(t.name(), "MidiTrack" | "AudioTrack") {
                self.content(t)?;
            }
        }
        self.outputs();
        Ok(())
    }
    /// Tracks that play into another one, which is a bus here if it holds no
    /// clips of its own.
    fn outputs(&mut self) {
        for (at, to) in std::mem::take(&mut self.outs) {
            let name = self.song.strips[at].name.clone();
            if to == "AudioOut/None" {
                self.song.strips[at].out = Out::Off;
            } else if to.ends_with("/Master") || to.ends_with("/Main") {
                self.song.strips[at].out = Out::Master;
            } else if let Some(id) = to.strip_prefix("AudioOut/Track.") {
                let id = id.split('/').next().and_then(|i| i.parse().ok());
                let Some(&bus) = id.and_then(|i: i64| self.ids.get(&i)) else {
                    continue;
                };
                let strip = &mut self.song.strips[bus];
                if strip.clips.is_empty() && strip.slots.is_empty() && bus != at {
                    if strip.role == Role::Track {
                        strip.role = Role::Return;
                    }
                    self.song.strips[at].out = Out::Strip(bus);
                } else {
                    self.report.of(
                        Fate::Approximated,
                        "Tracks that played into tracks with clips go to the master",
                        name,
                    );
                }
            } else if !to.ends_with("/GroupTrack") {
                self.report.of(
                    Fate::Approximated,
                    "Tracks with outputs of their own go to the master",
                    name,
                );
            }
        }
    }

    fn main(&mut self, m: Element<'a>) {
        let Some(mixer) = mixer(m) else { return };
        self.song.master = number(mixer, "Volume/Manual");
        let target = |name: &str| {
            let t = mixer.at(name)?.child("AutomationTarget")?;
            t.attr("Id")?.parse::<i64>().ok()
        };
        self.tempo = target("Tempo");
        self.meter = target("TimeSignature");
        self.song.tempo.push(Pace {
            beat: 0.,
            bpm: number(mixer, "Tempo/Manual").unwrap_or(120.),
            ramp: false,
        });
        let code = number(mixer, "TimeSignature/Manual").unwrap_or(201.);
        let (n, d) = signature(code);
        self.song.meter.push((0., n, d));
        if devices(m) > 0 {
            self.report
                .lost("Devices on the main track. The master has no effects here");
        }
    }

    fn track(&mut self, t: Element<'a>, role: Role) {
        let at = self.song.strips.len();
        let name = ["Name/EffectiveName", "Name/UserName", "Name"]
            .iter()
            .filter_map(|p| value(t, p))
            .find(|n| !n.trim().is_empty());
        let mut strip = Strip::new(clean(&name.unwrap_or_default()));
        strip.role = role;
        strip.color = rgb(t);
        strip.notes = t.name() == "MidiTrack";
        if let Some(id) = t.attr("Id").and_then(|i| i.parse().ok()) {
            self.ids.insert(id, at);
            strip.key = id.to_string();
        }
        if let Some(group) = number(t, "TrackGroupId").filter(|g| *g >= 0.) {
            self.groups.push((at, group as i64));
        }
        if role == Role::Return {
            self.returns.push(at);
        }
        if let Some(to) = value(t, "DeviceChain/AudioOutputRouting/Target") {
            self.outs.push((at, to.into_owned()));
        }
        if let Some(m) = mixer(t) {
            strip.volume = number(m, "Volume/Manual").unwrap_or(1.);
            strip.pan = number(m, "Pan/Manual").unwrap_or(0.);
            // The activator, which is on while the track can be heard.
            strip.mute = flag(m, "Speaker/Manual") == Some(false);
            strip.solo = flag(m, "SoloSink").unwrap_or(false);
            let mut name = |path: &str, goal, min: f64, max: f64| {
                let id = m.at(path).and_then(|p| p.child("AutomationTarget"));
                let id = id.and_then(|t| t.attr("Id")?.parse().ok());
                if let Some(id) = id {
                    self.targets.insert(id, (at, goal, min, max));
                }
            };
            name("Volume", Goal::Volume, 0., 2.);
            name("Pan", Goal::Pan, -1., 1.);
            name("Speaker", Goal::Mute, 1., 0.);
            let sends = m.child("Sends").into_iter().flat_map(|s| s.children());
            for (k, s) in sends.enumerate() {
                let Some(send) = s.child("Send") else {
                    continue;
                };
                // -70 dB stands for a send that is closed.
                let level = number(send, "Manual").filter(|v| *v > 0.000_32);
                if let Some(level) = level {
                    // The return is known by its place. They come last.
                    strip.sends.push((usize::MAX - k, level, false));
                }
            }
        }
        let count = devices(t);
        if count > 0 {
            self.report.of(
                Fate::Dropped,
                "Devices, which only the other program has, on",
                strip.name.clone(),
            );
        }
        self.song.strips.push(strip);
    }

    fn curves(&mut self, t: Element<'a>) {
        let list = t.at("AutomationEnvelopes/Envelopes");
        for e in list.into_iter().flat_map(|l| l.children()) {
            let Some(id) = number(e, "EnvelopeTarget/PointeeId") else {
                continue;
            };
            let events = e.at("Automation/Events");
            let events: Vec<(f64, f64)> = events
                .into_iter()
                .flat_map(|x| x.children())
                .filter_map(|x| {
                    let v = x.number("Value").or_else(|| {
                        let on = x.flag("Value")?;
                        Some(f64::from(u8::from(on)))
                    })?;
                    Some((x.number("Time")?, v))
                })
                .collect();
            let id = id as i64;
            if Some(id) == self.tempo {
                if events.len() > 1 {
                    for (time, bpm) in &events {
                        self.song.tempo.push(Pace {
                            beat: time.max(0.),
                            bpm: *bpm,
                            ramp: *time > BEFORE,
                        });
                    }
                }
                continue;
            }
            if Some(id) == self.meter {
                for (time, code) in &events {
                    let (n, d) = signature(*code);
                    self.song.meter.push((time.max(0.), n, d));
                }
                continue;
            }
            // One event is only the setting itself.
            if events.len() < 2 {
                continue;
            }
            let Some((at, goal, min, max)) = self.targets.get(&id).copied() else {
                self.report.lost("Automation of devices and sends");
                continue;
            };
            let shape = match goal {
                Goal::Mute => Shape::Hold,
                _ => Shape::Linear,
            };
            let points = events
                .iter()
                .map(|(time, v)| (time.max(0.), (v - min) / (max - min), shape));
            self.song.strips[at].lines.push(Line {
                goal,
                points: points.collect(),
            });
        }
    }

    fn content(&mut self, t: Element<'a>) -> Result<()> {
        let id = t.attr("Id").and_then(|i| i.parse().ok()).unwrap_or(-1);
        let Some(&at) = self.ids.get(&id) else {
            return Ok(());
        };
        let Some(main) = t.at("DeviceChain/MainSequencer") else {
            return Ok(());
        };
        // Clips of notes and of audio lie in places of different names.
        for path in [
            "ClipTimeable/ArrangerAutomation/Events",
            "Sample/ArrangerAutomation/Events",
        ] {
            for c in main.at(path).into_iter().flat_map(|e| e.children()) {
                if let Some(p) = self.clip(c, false)? {
                    self.song.strips[at].clips.push(p);
                }
            }
        }
        let slots = main.child("ClipSlotList");
        for (i, s) in slots.into_iter().flat_map(|s| s.children()).enumerate() {
            let held = s.at("ClipSlot/Value").or(s.child("Value"));
            for c in held.into_iter().flat_map(|v| v.children()) {
                if let Some(p) = self.clip(c, true)? {
                    if i < launcher::MAX_SCENES {
                        self.song.strips[at].slots.push((i, p));
                    } else {
                        self.report
                            .lost(told!("Scenes after the first {what}", what = launcher::MAX_SCENES));
                    }
                }
            }
        }
        Ok(())
    }

    fn clip(&mut self, c: Element<'a>, slot: bool) -> Result<Option<Piece>> {
        let audio = match c.name() {
            "MidiClip" => false,
            "AudioClip" => true,
            _ => return Ok(None),
        };
        self.clips += 1;
        ensure!(self.clips <= MAX_CLIPS, "This set has too many clips");
        let name = value(c, "Name").unwrap_or_default().into_owned();
        let start = number(c, "CurrentStart").or(c.number("Time")).unwrap_or(0.);
        let end = number(c, "CurrentEnd").unwrap_or(start);
        let get = |n: &str| number(c, &format!("Loop/{n}"));
        let (a, b) = (get("LoopStart").unwrap_or(0.), get("LoopEnd").unwrap_or(0.));
        let looped = flag(c, "Loop/LoopOn").unwrap_or(false);
        let relative = get("StartRelative").unwrap_or(0.);
        let (body, own) = if audio {
            match self.sound(c, &name) {
                Some((sound, beats)) => (Body::Audio(Box::new(sound)), beats),
                None => return Ok(None),
            }
        } else {
            (Body::Notes(Arc::new(self.notes(c, &name))), true)
        };
        let len = if slot {
            // Without a loop, the loop markers are where the clip begins and
            // ends. Its place in the arrangement means nothing here.
            b - a
        } else {
            end - start
        };
        if !(len > 0. && len.is_finite() && b > a) || !slot && start < 0. {
            self.report
                .lost(told!("Clip {name:?}, which has no length", name));
            return Ok(None);
        }
        let mut p = Piece::new(if slot { 0. } else { start }, len, body);
        p.name = name;
        p.color = color(c);
        p.silent = flag(c, "Disabled").unwrap_or(false);
        p.from = a + relative;
        // Clips that follow no tempo cannot loop there.
        p.cycle = (looped && own).then_some((a, b));
        p.stop = slot.then_some(b);
        if audio && !slot {
            let on = flag(c, "Fade").unwrap_or(true);
            let len = |n: &str| number(c, &format!("Fades/{n}")).unwrap_or(0.).max(0.);
            if on {
                p.fades = (len("FadeInLength"), len("FadeOutLength"));
            }
        }
        let inside = c.at("Envelopes/Envelopes");
        if inside.is_some_and(|e| e.children().next().is_some()) {
            self.report.lost("Automation inside clips");
        }
        Ok(Some(p))
    }
    fn notes(&mut self, c: Element<'a>, name: &str) -> Vec<Tone> {
        let mut out = vec![];
        for k in c
            .at("Notes/KeyTracks")
            .into_iter()
            .flat_map(|k| k.children())
        {
            let Some(key) = number(k, "MidiKey").filter(|k| (0. ..128.).contains(k)) else {
                continue;
            };
            for n in k.child("Notes").into_iter().flat_map(|n| n.children()) {
                let (Some(at), Some(len)) = (n.number("Time"), n.number("Duration")) else {
                    continue;
                };
                if len <= 0. {
                    continue;
                }
                if out.len() >= MAX_NOTES * 4 {
                    self.report.lost(told!(
                        "Notes of clip {name:?} after the first {what}",
                        name = own(name),
                        what = MAX_NOTES * 4
                    ));
                    return out;
                }
                let mut ops = notefx::Operators {
                    mute: n.flag("IsEnabled") == Some(false),
                    ..Default::default()
                };
                if let Some(chance) = n.number("Probability") {
                    ops.chance = (chance * 100.).round().clamp(0., 100.) as u8;
                }
                if n.number("VelocityDeviation").is_some_and(|v| v != 0.) {
                    self.report.lost("Random velocities of notes");
                }
                out.push(Tone {
                    at,
                    len,
                    key: key as u8,
                    velocity: n.number("Velocity").unwrap_or(100.).round().clamp(1., 127.) as u8,
                    channel: 0,
                    expression: Default::default(),
                    ops,
                });
            }
        }
        let bends = c.at("Notes/PerNoteEventStore/EventLists");
        if bends.is_some_and(|e| e.children().next().is_some()) {
            self.report
                .lost(told!("Expression curves of notes in {name:?}", name = own(name)));
        }
        out.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.key.cmp(&b.key)));
        out
    }
    /// The sound of a clip, and whether it follows the tempo.
    fn sound(&mut self, c: Element<'a>, name: &str) -> Option<(Sound, bool)> {
        let Some(file) = reference(c.at("SampleRef/FileRef")) else {
            self.report
                .lost(told!("Clip {name:?}, which names no audio", name = own(name)));
            return None;
        };
        let warped = flag(c, "IsWarped").unwrap_or(false);
        let mut a = Sound {
            file,
            beats: warped,
            gain: number(c, "SampleVolume").unwrap_or(1.),
            cents: number(c, "PitchCoarse").unwrap_or(0.) * 100.
                + number(c, "PitchFine").unwrap_or(0.),
            ..Sound::default()
        };
        if a.gain > f64::from(level::MAX_GAIN) {
            a.gain = level::MAX_GAIN.into();
        }
        if !warped {
            return Some((a, false));
        }
        let markers = c.child("WarpMarkers");
        a.warp = markers
            .into_iter()
            .flat_map(|m| m.children())
            .filter_map(|m| m.number("BeatTime").zip(m.number("SecTime")))
            .take(elastic::MAX_ANCHORS + 1)
            .collect();
        if a.warp.len() > elastic::MAX_ANCHORS {
            a.warp.pop();
            self.report.lost(told!(
                "Warp markers of {name:?} after the first {what}",
                name = own(name),
                what = elastic::MAX_ANCHORS
            ));
        }
        a.warp.sort_by(|x, y| x.0.total_cmp(&y.0));
        a.warp.dedup_by(|x, y| x.0 == y.0);
        if a.warp.len() < 2 {
            self.report.rough(told!(
                "{name:?} has no usable warp markers and plays at its own speed",
                name = own(name)));
            a.warp.clear();
            return Some((a, true));
        }
        // Beats, tones, texture, re-pitch, complex, (none), complex pro.
        let mode = match number(c, "WarpMode").unwrap_or(4.) as i64 {
            0 => Mode::Slice,
            3 => Mode::Raw,
            _ => Mode::Stretch,
        };
        if mode == Mode::Raw {
            a.cents = 0.;
        }
        self.report
            .rough("Warp modes became the closest stretch modes, which sound different");
        a.style = Some(Style {
            mode,
            formants: number(c, "WarpMode") == Some(6.),
            ..Style::fresh()
        });
        Some((a, true))
    }
}

fn mixer(t: Element<'_>) -> Option<Element<'_>> {
    t.at("DeviceChain/Mixer")
}
fn devices(t: Element) -> usize {
    let own = t.at("DeviceChain/DeviceChain/Devices");
    own.map_or(0, |d| d.children().count())
}
/// Meters are one number: numerators from 1 to 99 for each power of two.
fn signature(code: f64) -> (u32, u32) {
    let code = code.clamp(0., 99. * 5. - 1.) as u32;
    (code % 99 + 1, 1 << (code / 99))
}
/// The path of a file as the set gives it, below its folder where possible.
fn reference(f: Option<Element>) -> Option<String> {
    let f = f?;
    let relative = f.child("RelativePath")?;
    let path = match relative.attr("Value") {
        Some(v) if !v.is_empty() => v.into_owned(),
        _ => {
            // Earlier versions list the folders one by one.
            let parts = relative.children().filter_map(|d| d.attr("Dir"));
            let mut parts: Vec<String> = parts.map(|d| d.into_owned()).collect();
            parts.extend(value(f, "Name").map(|n| n.into_owned()));
            parts.join("/")
        }
    };
    if path.is_empty() {
        return value(f, "Path")
            .or(value(f, "Name"))
            .map(|p| p.into_owned());
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::{super::inflate::gzip, *};

    fn clip(
        kind: &str,
        place: (f64, f64),
        cycle: (f64, f64, bool),
        name: &str,
        more: &str,
    ) -> String {
        format!(
            r#"<{kind} Id="0" Time="{0}"><CurrentStart Value="{0}"/><CurrentEnd Value="{1}"/>
            <Loop><LoopStart Value="{2}"/><LoopEnd Value="{3}"/><StartRelative Value="0"/><LoopOn Value="{4}"/></Loop>
            <Name Value="{name}"/><ColorIndex Value="1"/>{more}</{kind}>"#,
            place.0, place.1, cycle.0, cycle.1, cycle.2
        )
    }
    const NOTES: &str = r#"<Notes><KeyTracks><KeyTrack Id="0"><Notes>
        <MidiNoteEvent Time="0" Duration="0.5" Velocity="100" OffVelocity="64" IsEnabled="true"/>
        <MidiNoteEvent Time="1" Duration="0.25" Velocity="64" Probability="0.5" IsEnabled="true"/>
        </Notes><MidiKey Value="60"/></KeyTrack><KeyTrack Id="1"><Notes>
        <MidiNoteEvent Time="3" Duration="1" Velocity="1" IsEnabled="false"/></Notes><MidiKey Value="67"/></KeyTrack></KeyTracks></Notes>"#;
    fn sample(path: &str, warp: &str) -> String {
        format!(
            r#"<SampleRef><FileRef><RelativePath Value="{path}"/><Path Value="/somewhere/else/{path}"/></FileRef></SampleRef>
            <SampleVolume Value="0.5"/><Fade Value="true"/><Fades><FadeInLength Value="0.5"/><FadeOutLength Value="1"/></Fades>{warp}"#
        )
    }
    fn track(kind: &str, id: u32, name: &str, group: i32, mix: &str, content: &str) -> String {
        format!(
            r#"<{kind} Id="{id}"><Name><EffectiveName Value="{name}"/><UserName Value=""/></Name><Color Value="3"/>
            <TrackGroupId Value="{group}"/>{mix}<DeviceChain><Mixer>
            <Volume><Manual Value="0.5"/><AutomationTarget Id="{id}1"/></Volume><Pan><Manual Value="-0.25"/><AutomationTarget Id="{id}2"/></Pan>
            <Speaker><Manual Value="{on}"/><AutomationTarget Id="{id}3"/></Speaker>
            <Sends><TrackSendHolder Id="0"><Send><Manual Value="0.25"/></Send></TrackSendHolder>
            <TrackSendHolder Id="1"><Send><Manual Value="0.0003162277571"/></Send></TrackSendHolder></Sends></Mixer>
            {content}<AudioOutputRouting><Target Value="{out}"/></AudioOutputRouting></DeviceChain></{kind}>"#,
            out = match id {
                7 => "AudioOut/GroupTrack",
                13 => "AudioOut/Track.15/TrackIn",
                15 => "AudioOut/None",
                _ => "AudioOut/Master",
            },
            on = id != 9
        )
    }
    fn set() -> String {
        let midi = format!(
            r#"<MainSequencer><ClipSlotList><ClipSlot Id="0"><ClipSlot><Value/></ClipSlot></ClipSlot>
            <ClipSlot Id="1"><ClipSlot><Value>{}</Value></ClipSlot></ClipSlot></ClipSlotList>
            <ClipTimeable><ArrangerAutomation><Events>{}</Events></ArrangerAutomation></ClipTimeable></MainSequencer>
            <DeviceChain><Devices><InstrumentVector/></Devices></DeviceChain>"#,
            clip("MidiClip", (0., 4.), (1., 3., true), "Slot", NOTES),
            clip(
                "MidiClip",
                (4., 14.),
                (0., 4., true),
                "Riff &amp; roll",
                NOTES
            ),
        );
        let warp = r#"<IsWarped Value="true"/><WarpMode Value="4"/><PitchCoarse Value="2"/><WarpMarkers>
            <WarpMarker Id="0" SecTime="0" BeatTime="0"/><WarpMarker Id="1" SecTime="2" BeatTime="4"/>
            <WarpMarker Id="2" SecTime="2.015625" BeatTime="4.03125"/></WarpMarkers>"#;
        let plain = r#"<IsWarped Value="false"/>"#;
        let audio = format!(
            r#"<MainSequencer><Sample><ArrangerAutomation><Events>{}{}{}{}</Events></ArrangerAutomation></Sample></MainSequencer>"#,
            clip(
                "AudioClip",
                (0., 8.),
                (0., 8., true),
                "Beat",
                &sample("Samples/Beat.wav", warp)
            ),
            clip(
                "AudioClip",
                (8., 12.),
                (0.5, 2.5, false),
                "Raw",
                &sample("Samples/Beat.wav", plain)
            ),
            clip(
                "AudioClip",
                (16., 20.),
                (0., 4., false),
                "Lost",
                &sample("Samples/Lost.wav", plain)
            ),
            clip(
                "AudioClip",
                (20., 24.),
                (0., 4., false),
                "Out",
                &sample("../../outside.wav", plain)
            ),
        );
        let curve = r#"<AutomationEnvelopes><Envelopes><AutomationEnvelope Id="0"><EnvelopeTarget><PointeeId Value="71"/></EnvelopeTarget>
            <Automation><Events><FloatEvent Id="0" Time="-63072000" Value="0.5"/><FloatEvent Id="1" Time="4" Value="1"/></Events></Automation>
            </AutomationEnvelope></Envelopes></AutomationEnvelopes>"#;
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><Ableton MajorVersion="5" Creator="Another program 11.3"><LiveSet><Tracks>{}{}{}{}{}{}</Tracks>
            <MasterTrack><DeviceChain><Mixer><Volume><Manual Value="0.8"/></Volume>
            <Tempo><Manual Value="90"/><AutomationTarget Id="8"/></Tempo>
            <TimeSignature><Manual Value="200"/><AutomationTarget Id="10"/></TimeSignature></Mixer></DeviceChain></MasterTrack>
            <Scenes><Scene Id="0"><Name Value="Start"/></Scene><Scene Id="1"><Name Value=""/></Scene></Scenes>
            <Locators><Locators><Locator Id="0"><Time Value="6"/><Name Value="Drop"/></Locator></Locators></Locators>
            </LiveSet></Ableton>"#,
            track("GroupTrack", 5, "Band", -1, "", ""),
            track("MidiTrack", 7, "Keys", 5, curve, &midi),
            track("AudioTrack", 9, "Loops", -1, "", &audio),
            track("AudioTrack", 13, "Into the bus", -1, "", ""),
            track("AudioTrack", 15, "Side bus", -1, "", ""),
            track("ReturnTrack", 11, "Verb", -1, "", ""),
        )
    }
    fn folder() -> Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let set = dir.path().join("Project");
        std::fs::create_dir_all(set.join("Samples"))?;
        let demo = Session::demo()?;
        std::fs::copy(&demo.tracks[0].media.path, set.join("Samples/Beat.wav"))?;
        std::fs::copy(&demo.tracks[0].media.path, dir.path().join("outside.wav"))?;
        Ok(dir)
    }

    #[test]
    fn a_set_becomes_a_project() -> Result<()> {
        let dir = folder()?;
        let path = dir.path().join("Project/Set.als");
        std::fs::write(&path, gzip(set().as_bytes()))?;
        let got = super::super::open(&path, &Progress::default())?;
        let s = &got.session;
        assert_eq!((got.title.as_str(), s.bpm, s.meter), ("Set", 90.into(), 3));
        assert_eq!(s.master, 0.8);
        let names: Vec<_> = s.tracks.iter().map(|t| t.lane.name.as_str()).collect();
        assert_eq!(names, ["Keys", "Loops", "Into the bus"]);
        let buses: Vec<_> = s.routing.buses.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(buses, ["Band", "Side bus", "Verb"]);
        // The group is a folder, and its bus carries what lies in it.
        let f = &s.folders[0];
        assert_eq!((s.folders.len(), f.name.as_str(), f.parent), (1, "Band", 0));
        assert_eq!(f.bus, s.routing.buses[0].id);
        assert!(f.look.color > 0 && s.tracks[0].lane.look == f.look);
        let inside: Vec<_> = s.tracks.iter().map(|t| t.lane.folder).collect();
        assert_eq!(inside, [f.id, 0, 0]);
        // Locators are markers, also between the bars.
        let beat = 32_000;
        assert_eq!((s.cues.len(), s.cues[0].frame), (1, 6 * beat));
        assert_eq!(s.cues[0].name, "Drop");
        use crate::audio::routing::Output;
        assert_eq!(s.routing.buses[1].output, Output::Off);
        let side = Output::Bus(s.routing.buses[1].id);
        assert_eq!(s.tracks[2].lane.routing.output, side);
        let (keys, loops) = (&s.tracks[0].lane, &s.tracks[1].lane);
        let band = crate::audio::routing::Output::Bus(s.routing.buses[0].id);
        assert_eq!(
            (keys.volume, keys.pan, keys.routing.output),
            (0.5, -0.25, band)
        );
        assert_eq!((keys.mute, loops.mute), (false, true));
        assert_eq!(keys.routing.sends.len(), 1);
        assert_eq!(keys.routing.sends[0].bus, s.routing.buses[2].id);
        let beat = 32_000;
        let places: Vec<_> = keys
            .clips
            .iter()
            .map(|c| (c.start / beat, c.len / beat))
            .collect();
        // Ten beats of a loop of four are one clip.
        assert_eq!(places, [(4, 10)]);
        assert_eq!(keys.clips[0].repeat().map(|r| r.len), Some(4 * PPQ));
        assert_eq!(keys.clips[0].cue().name, "Riff & roll");
        let q = keys.sequence.as_ref().unwrap();
        let notes: Vec<_> = q
            .notes
            .iter()
            .map(|n| (n.tick, n.key, n.len, n.velocity))
            .collect();
        assert_eq!(
            notes,
            [(0, 60, 240, 100), (480, 60, 120, 64), (1_440, 67, 480, 1)]
        );
        assert_eq!((q.notes[1].ops.chance, q.notes[2].ops.mute), (50, true));
        let slot = keys.slot(1).context("no slot")?;
        assert_eq!(
            (slot.len, slot.offset, slot.cue().looped),
            (2 * beat, beat, true)
        );
        assert_eq!(s.scene(0).name, "Start");
        let curve = &keys.curves[0];
        assert_eq!((curve.points[0].at, curve.points[0].value), (0, 0.25));
        assert_eq!((curve.points[1].at, curve.points[1].value), (4 * beat, 0.5));
        // Eight beats of a loop at 120 BPM, two semitones up, at 90.
        let w = elastic::Warp::of(&loops.clips[0])?;
        assert_eq!((w.cents(), w.beats()), (200, Some(8.)));
        let ends = (w.anchors()[0], w.anchors()[w.anchors().len() - 1]);
        assert_eq!(ends, ((0, 0), (192_000, 8 * beat)));
        assert_eq!(loops.clips[0].level.gain, 0.5);
        assert_eq!(loops.clips[0].fade_in.map(|f| f.1 - f.0), Some(beat / 2));
        assert_eq!(
            (loops.clips[1].offset, loops.clips[1].start),
            (24_000, 8 * beat)
        );
        assert_eq!(loops.clips.len(), 2);
        let text = got.report.to_string();
        for word in [
            "experimental",
            "Lost.wav",
            "outside.wav",
            "only the other program has",
            "1 marker",
        ] {
            assert!(text.contains(word), "{word} in {text}");
        }
        Ok(())
    }
    #[test]
    fn older_references_and_damage() -> Result<()> {
        let text = r#"<FileRef><RelativePath><RelativePathElement Id="0" Dir="Samples"/>
            <RelativePathElement Id="1" Dir="Imported"/></RelativePath><Name Value="a.wav"/></FileRef>"#;
        let doc = Document::parse(text.as_bytes().to_vec())?;
        assert_eq!(
            reference(Some(doc.root())).as_deref(),
            Some("Samples/Imported/a.wav")
        );
        assert_eq!(
            (signature(201.), signature(3.), signature(302.)),
            ((4, 4), (4, 1), (6, 8))
        );

        let dir = folder()?;
        let path = dir.path().join("Project/Set.als");
        let quiet = Progress::default();
        let good = gzip(set().as_bytes());
        for cut in (0..good.len()).step_by(97) {
            std::fs::write(&path, &good[..cut])?;
            assert!(super::super::open(&path, &quiet).is_err());
        }
        let text = set();
        let places: Vec<_> = text.match_indices("Value=\"").map(|m| m.0 + 7).collect();
        for (i, at) in places.iter().enumerate().step_by(3) {
            let end = at + text[*at..].find('"').unwrap();
            let odd = ["", "-1", "1e300", "nan", "true", "-0.0001", "99999999"][i % 7];
            let mut bad = text.clone();
            bad.replace_range(*at..end, odd);
            std::fs::write(&path, gzip(bad.as_bytes()))?;
            let _ = super::super::open(&path, &quiet);
        }
        std::fs::write(&path, gzip(b"<Other/>"))?;
        assert!(super::super::open(&path, &quiet).is_err());
        Ok(())
    }
}
