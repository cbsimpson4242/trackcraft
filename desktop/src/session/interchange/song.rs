// SPDX-License-Identifier: GPL-3.0-or-later
//! What every exchange format is read into, and how it becomes a project.
//!
//! Places are in beats, quarter notes from the start of the song, as in the
//! files. TrackCraft keeps time in frames, so the tempo map, with its fractions
//! and its curves, is settled first and everything else is placed on it.
use super::{
    super::{
        clips::{self, Phrase, Repeat, View, LEAST, MAX_TAPE},
        elastic::{Chart, Edit},
        expression::{self, LIFE},
        folders::{Folder, Look, MAX_FOLDERS, MAX_NESTED, Tree},
        globals::Globals,
        launcher::{Cue, Scene},
        level::MAX_POINT,
        stretch::{Mode, Progress, Style},
        *,
    },
    hue_rgb, track_hue,
    rack::{self, Player, Unit},
    Fate, Report,
};
use crate::audio::{
    automation::{self, Curve, Owner, Param, Point, Shape},
    exact::Exact as _,
    plugins::{Plugin, Tap},
    routing::{self, Output},
    sound,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

#[path = "song/clips.rs"]
mod notes;
#[path = "song/events.rs"]
pub mod events;
#[cfg(test)]
#[path = "song/limits.rs"]
mod limits;

const FRAMES: f64 = RATE as f64;
/// Pieces one looped clip may be repeated in.
const MAX_REPEATS: usize = 4096;
const MAX_SECTIONS: usize = 512;
/// Tempo changes, meters or markers looked at. The rest is left out.
const MAX_EVENTS: usize = 8192;
/// Clips of a whole project, with every round of a loop counted.
const MAX_PIECES: usize = 200_000;

#[derive(Default)]
pub struct Song {
    pub tempo: Vec<Pace>,
    /// Beat, numerator and denominator.
    pub meter: Vec<(f64, u32, u32)>,
    /// Named places.
    pub cues: Vec<(f64, String)>,
    /// Changes of the key.
    pub keys: Vec<(f64, Option<key::Key>)>,
    /// What is written about some of them, by beat.
    pub remarks: Vec<(f64, String)>,
    /// What markers chose as their colour, by the same place.
    pub hues: Vec<(f64, u32)>,
    /// Places where bars are counted from anew though nothing else changes.
    pub breaks: Vec<f64>,
    pub strips: Vec<Strip>,
    pub scenes: Vec<Scene>,
    pub master: Option<f64>,
    /// Settings of the whole project from TrackCraft itself.
    pub exact: Option<Exact>,
}
/// A tempo from a beat on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub beat: f64,
    pub bpm: f64,
    /// Moves evenly to the next one instead of staying.
    pub ramp: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Role {
    #[default]
    Track,
    /// A bus for the tracks that play into it.
    Group,
    Return,
    /// Tracks and folders lie in it. What feeds it is heard through a bus, if
    /// it has one.
    Folder {
        bus: bool,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Out {
    #[default]
    Master,
    /// By position in the song.
    Strip(usize),
    Off,
}
/// A track, group or return.
#[derive(Default)]
pub struct Strip {
    /// Its name inside the file.
    pub key: String,
    pub name: String,
    pub role: Role,
    /// The folder around it, by position in the song.
    pub inside: Option<usize>,
    /// 0xRRGGBB.
    pub color: Option<u32>,
    pub out: Out,
    /// Linear.
    pub volume: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Deactivated, and what is written about it.
    pub off: bool,
    pub comment: String,
    /// Strip, level and whether it is taken before the fader.
    pub sends: Vec<(usize, f64, bool)>,
    pub clips: Vec<Piece>,
    /// By scene.
    pub slots: Vec<(usize, Piece)>,
    pub gear: Vec<Gear>,
    pub lines: Vec<Line>,
    pub program: Option<u8>,
    /// Holds notes, also while it is empty.
    pub notes: bool,
    pub extra: Option<Extra>,
}
impl Strip {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            volume: 1.,
            ..Self::default()
        }
    }
}
/// Automation in beats, with values from 0 to 1 of the target's range.
#[derive(Clone, Debug)]
pub struct Line {
    pub goal: Goal,
    pub points: Vec<(f64, f64, Shape)>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Of a fader that reaches twice unity.
    Volume,
    Pan,
    Mute,
    Send(usize),
    /// Ahead of the devices, with the range of the fader.
    Gain,
    /// A device of the strip and one of its parameters.
    Gear(usize, usize),
}
pub struct Gear {
    pub name: String,
    pub on: bool,
    /// Deactivated.
    pub off: bool,
    pub what: What,
}
pub enum What {
    /// One of TrackCraft's own, with its state.
    Own(Unit, Value),
    Plugin(Box<Plugin>),
    /// A device that all programs know, as a module, and which of the
    /// module's parameters each of its parameters is.
    Module(sound::Module, Vec<usize>),
    Unknown,
}
/// One clip.
#[derive(Clone, Debug)]
pub struct Piece {
    pub at: f64,
    pub len: f64,
    pub name: String,
    /// One of the launcher's colours, or zero.
    pub color: u32,
    pub silent: bool,
    pub comment: String,
    /// Lengths in beats.
    pub fades: (f64, f64),
    pub body: Body,
    /// Where in the content it begins to play.
    pub from: f64,
    pub cycle: Option<(f64, f64)>,
    /// The part of the content a launched clip has, where that is known to be
    /// more than what it plays from there.
    pub begin: Option<f64>,
    pub stop: Option<f64>,
    /// Automation in content time.
    pub lines: Vec<Line>,
    /// What TrackCraft kept about this very clip.
    pub exact: Option<Box<Clip>>,
    /// Where that one ended when it was written, as another lay on it.
    pub end: Option<u64>,
}
impl Piece {
    pub fn new(at: f64, len: f64, body: Body) -> Self {
        Self {
            at,
            len,
            name: String::new(),
            color: 0,
            silent: false,
            comment: String::new(),
            fades: (0., 0.),
            body,
            from: 0.,
            cycle: None,
            begin: None,
            stop: None,
            lines: vec![],
            exact: None,
            end: None,
        }
    }
    /// A looped clip of an arrangement as clips that play one after another.
    pub fn unrolled(&self) -> (Vec<Self>, bool) {
        let Some((a, b)) = self.cycle.filter(|(a, b)| b - a > 1e-6) else {
            let mut one = self.clone();
            one.cycle = None;
            return (vec![one], true);
        };
        let mut out = vec![];
        let (mut done, mut from) = (0., self.from);
        // Playing from behind the loop goes on without ever reaching it.
        while self.len - done > 1e-9 && out.len() < MAX_REPEATS {
            let rest = self.len - done;
            let len = if from < b - 1e-9 {
                (b - from).min(rest)
            } else {
                rest
            };
            let mut p = self.clone();
            (p.at, p.len, p.from, p.cycle) = (self.at + done, len, from, None);
            if done > 0. {
                p.fades.0 = 0.;
            }
            if len < rest - 1e-9 {
                p.fades.1 = 0.;
            }
            out.push(p);
            done += len;
            from = a;
        }
        (out, self.len - done <= 1e-9)
    }
}
#[derive(Clone, Debug)]
pub enum Body {
    Audio(Box<Sound>),
    Notes(Arc<Vec<Tone>>),
    /// Further clips of audio.
    Events(Box<events::Inner>),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    pub file: String,
    /// Content time is in beats. Otherwise it is in seconds.
    pub beats: bool,
    /// Content time and seconds of the file. Without any, the file plays as it
    /// is and content time is its own.
    pub warp: Vec<(f64, f64)>,
    pub style: Option<Style>,
    pub gain: f64,
    pub pan: f64,
    pub cents: f64,
    /// Content time and linear gain.
    pub swell: Vec<(f64, f64)>,
    /// Content time and cents.
    pub bend: Vec<(f64, f64)>,
    /// Content time and pan, if it moves.
    pub sweep: Vec<(f64, f64)>,
}
/// A note in content beats.
#[derive(Clone, Debug, PartialEq)]
pub struct Tone {
    pub at: f64,
    pub len: f64,
    pub key: u8,
    pub velocity: u8,
    pub channel: u8,
    pub expression: sequence::Expression,
    pub ops: notefx::Operators,
}

/// What TrackCraft knows about a track beyond what the format can say.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extra {
    /// Without clips, notes and devices.
    pub lane: Lane,
    /// Its position in the project.
    #[serde(default)]
    pub place: usize,
    /// In the order of the clips in the file.
    pub clips: Vec<Clip>,
    pub slots: Option<Vec<Option<Clip>>>,
    /// How they share the notes of the track, if they have notes of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tape: Option<Box<Tape>>,
    /// Tick, key and playing conditions of notes that have any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ops: Vec<(u32, u8, notefx::Operators)>,
    /// Notes that never play, which the format cannot mark.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<Note>,
    /// Tick, key and expression of notes that have curves. Used while they are
    /// still those in the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feel: Vec<(u32, u8, sequence::Expression)>,
    /// The stand-in for clips on a track without any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blank: Option<Clip>,
    /// Files with the samples of an instrument that was printed to audio. Its
    /// settings and notes are still in `lane`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<String>,
    /// Pages of remote controls for the plug-in.
    #[serde(default, skip_serializing_if = "control::Book::is_empty")]
    pub remotes: control::Book,
    /// The plug-in with all that the format has no words for, without its state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<Box<Plugin>>,
    /// Values of plug-in parameters inside its saved state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bases: Vec<f64>,
    /// The gain curve stands on the fader in the file, and the pan curve too.
    #[serde(default)]
    pub on_fader: (bool, bool),
}
/// Where the notes of each clip are on the tape of a track.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tape {
    pub bars: u32,
    pub phrases: Vec<Phrase>,
    /// The frame where each clip of the arrangement ends in the file, as others
    /// may lie on it here.
    pub ends: Vec<u64>,
    /// Every clip came with the notes that it plays only.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub part: bool,
}
fn is_none(id: &u16) -> bool {
    *id == 0
}
/// The same for the project.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exact {
    #[serde(default)]
    pub play: notefx::Play,
    #[serde(default)]
    pub launcher: launcher::Launcher,
    pub quantum: u32,
    /// Names of tracks and buses in the file, in their order here.
    pub order: Vec<String>,
    #[serde(default)]
    pub tracks: BTreeMap<String, Extra>,
    /// Without effects.
    #[serde(default)]
    pub buses: BTreeMap<String, routing::Bus>,
    /// Groups that are numbered groups here.
    #[serde(default)]
    pub groups: BTreeMap<String, u16>,
    #[serde(default)]
    pub retired: u16,
    /// The bus that everything passes on its way to the master.
    #[serde(default, skip_serializing_if = "is_none")]
    pub main: u16,
    /// The crossfader and the levels of the cue.
    #[serde(default, skip_serializing_if = "routing::Master::is_default")]
    pub desk: routing::Master,
    /// The folders and their names in the file, in their order here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<(String, Folder)>,
    /// The project's title, where the piece has another.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Levels of the older groups, whether or not a track uses them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<f32>,
    /// Tempo and meter, with the sections that change neither.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Marker>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<range::Flag>,
    #[serde(default, skip_serializing_if = "range::Info::is_default")]
    pub info: Box<range::Info>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mappings: Vec<control::Mapping>,
    #[serde(default, skip_serializing_if = "Globals::is_default")]
    pub globals: Box<Globals>,
    #[serde(default, skip_serializing_if = "key::Tonal::is_default")]
    pub tonal: Box<key::Tonal>,
    /// Lanes of the project and its buses. Those of tracks are in `lane`.
    #[serde(default, skip_serializing_if = "lanes::Shared::is_default")]
    pub strands: Box<lanes::Shared>,
    #[serde(default, skip_serializing_if = "stems::Shared::is_default")]
    pub stems: Box<stems::Shared>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretching: Option<Mode>,
    /// The rate that it plays at, if that is not the usual one.
    #[serde(default, skip_serializing_if = "crate::session::is_file")]
    pub rate: Rate,
}
impl Exact {
    /// What is known without looking at tracks. Every field of a project is
    /// named here: a new one has to be put in one of these places, or it is
    /// lost on the way through a file of another program.
    pub fn of(s: &Session) -> Self {
        let Session {
            // Belongs to the engine.
            origin: _,
            // Written in words of the format.
            bpm: _,
            meter: _,
            tempo: _,
            master: _,
            // Written with the strips they belong to.
            tracks: _,
            folders: _,
            // Belongs to the running program.
            cycle: _,
            rate: _,
            play,
            launcher,
            quantum,
            routing:
                routing::Routing {
                    buses: _,
                    retired,
                    main,
                    master: desk,
                },
            markers,
            bus_gain,
            extra_groups,
            cues,
            info,
            mappings,
            globals,
            tonal,
            strands,
            stems,
            stretching,
            chosen,
            // Only parts of projects have these.
            outside: _,
            // And only copies to render have this.
            counted: _,
        } = s;
        Self {
            play: *play,
            launcher: launcher.clone(),
            quantum: *quantum,
            retired: *retired,
            main: *main,
            desk: desk.clone(),
            levels: [&[*bus_gain], &extra_groups[..]].concat(),
            sections: markers.clone(),
            cues: cues.clone(),
            info: info.clone(),
            mappings: mappings.clone(),
            globals: globals.clone(),
            tonal: tonal.clone(),
            strands: strands.clone(),
            stems: stems.clone(),
            stretching: *stretching,
            rate: *chosen,
            ..Self::default()
        }
    }
    fn folder(&self, key: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.0 == key).map(|f| &f.1)
    }
}

// ----------------------------------------------------------------- time

/// Beats against frames, before the start of the song as well.
#[derive(Clone, Debug)]
pub struct Clock(Vec<Section>, Option<Arc<[Section]>>);
impl Clock {
    pub fn of(s: &Session) -> Self {
        let map = s.sections();
        // Only a project in the newer form has notes that run along its map.
        let own = (!s.tempo.is_default()).then(|| map.clone().into());
        Self(map, own)
    }
    /// One tempo throughout.
    pub fn steady(bpm: Bpm) -> Self {
        let one = Section {
            bpm,
            to: bpm,
            ..Section::default()
        };
        Self(vec![one], None)
    }
    /// The clock of a file, before a project has taken its tempo over.
    pub fn exact(tempo: &[Pace]) -> Self {
        let mut s = Session::default();
        let first = tempo::Meter {
            at: 0,
            over: 4,
            under: 4,
        };
        // Points out of `steps` are always good ones.
        let _ = s.set_tempo_map(&points(tempo), &[first]);
        Self::of(&s)
    }
    pub fn frame(&self, beat: f64) -> f64 {
        tempo::place(&self.0, beat)
    }
    pub fn beat(&self, frame: f64) -> f64 {
        tempo::beat(&self.0, frame)
    }
    /// Beats where the tempo changes.
    fn bends(&self) -> impl Iterator<Item = f64> + '_ {
        self.0[1..].iter().map(|s| s.beats)
    }
    /// The clock that notes are written with. Under a tempo curve that is the
    /// tempo of their track, and each clip is laid along the curve afterwards.
    fn of_notes(&self, bpm: Bpm, job: &Job) -> Self {
        match self.curve() {
            _ if job.slot.is_some() => self.launched(bpm),
            None => self.clone(),
            Some(map) => Self::steady(bpm.scaled(job.pace(bpm, map))),
        }
    }
    /// The clock of launched notes. In a project of the newer form that is the
    /// tempo of their track.
    pub fn launched(&self, bpm: Bpm) -> Self {
        match self.steps_aside() {
            true => Self::steady(bpm),
            false => self.clone(),
        }
    }
    /// Whether launched notes have a clock of their own.
    pub fn steps_aside(&self) -> bool {
        self.1.is_some()
    }
    fn curve(&self) -> Option<&Arc<[Section]>> {
        self.1.as_ref().filter(|_| !self.one())
    }
    /// Whether it only ever knows one tempo.
    pub fn one(&self) -> bool {
        self.0.iter().all(|s| s.steady() && s.bpm == self.0[0].bpm)
    }
}
/// Tempo points of a project for those of a file.
fn points(tempo: &[Pace]) -> Vec<tempo::Point> {
    let point = |p: &Pace| tempo::Point {
        at: tempo::parts(p.beat),
        bpm: Bpm::near(p.bpm),
        ramp: p.ramp,
    };
    tempo.iter().map(point).collect()
}

/// Tempo points in order, from beat zero on, as many as a project holds.
pub fn steps(tempo: &[Pace], report: &mut Report) -> Vec<Pace> {
    let mut list: Vec<Pace> = tempo
        .iter()
        .copied()
        .filter(|p| p.beat.is_finite() && p.bpm.is_finite() && p.bpm > 0.)
        .collect();
    list.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    let mut out: Vec<Pace> = vec![];
    for p in list {
        let p = Pace {
            beat: p.beat.max(0.),
            ..p
        };
        let same = |q: &Pace| p.beat - q.beat < 1e-6;
        // A ramp arrives at the first of several at one place. The last counts
        // from there on.
        let arrives = out.len() > 1 && out[out.len() - 2].ramp;
        match out.last().copied() {
            Some(last) if same(&last) => {
                let twin = out.len() > 1 && same(&out[out.len() - 2]);
                if !arrives || twin {
                    out.pop();
                }
                out.push(p);
            }
            _ => out.push(p),
        }
    }
    match out.first_mut() {
        None => out.push(Pace {
            beat: 0.,
            bpm: 120.,
            ramp: false,
        }),
        Some(first) => first.beat = 0.,
    }
    if out.len() > tempo::MAX_POINTS {
        report.lost(format!(
            "Tempo changes after the first {}",
            tempo::MAX_POINTS
        ));
        out.truncate(tempo::MAX_POINTS);
    }
    let odd = |p: &&Pace| !(20. ..=666.).contains(&p.bpm);
    if let Some(p) = out.iter().find(odd) {
        report.rough(format!(
            "{} BPM is outside of 20 to 666, and became the closest tempo",
            (p.bpm * 1000.).round() / 1000.
        ));
    }
    out
}
/// A time signature as TrackCraft has them.
fn signature(n: u32, d: u32, report: &mut Report) -> (u8, u8) {
    if (1..=32).contains(&n) && tempo::UNDER.contains(&(d.min(255) as u8)) && d <= 32 {
        return (n as u8, d as u8);
    }
    // Bars that are as long, or nearly, in quarter notes.
    let bar = if d > 0 { (n * 4).div_ceil(d) } else { 4 };
    let bar = bar.clamp(1, 32);
    report.rough(format!("Bars of {n}/{d} became bars of {bar}/4"));
    (bar as u8, 4)
}

/// Set the tempo, meter, sections and markers of a project, and get the clock
/// that everything in the song is placed with.
pub fn settle(s: &mut Session, song: &Song, report: &mut Report) -> Result<Clock> {
    let tempo = steps(&song.tempo, report);
    for (what, count) in [
        ("Time signatures", song.meter.len()),
        ("Bar lines", song.breaks.len()),
        ("Key changes", song.keys.len()),
    ] {
        if count > MAX_EVENTS {
            report.lost(format!("{what} after the first {MAX_EVENTS}"));
        }
    }
    let mut meter: Vec<(f64, u8, u8)> = vec![];
    for &(beat, n, d) in song.meter.iter().take(MAX_EVENTS) {
        if beat.is_finite() {
            let (n, d) = signature(n, d, report);
            meter.push((beat.max(0.), n, d));
        }
    }
    meter.sort_by(|a, b| a.0.total_cmp(&b.0));
    let breaks: Vec<f64> = song.breaks.iter().copied().take(MAX_EVENTS).collect();
    let whole = |p: &Pace| p.bpm.fract().abs() < 1e-9 && (30. ..=300.).contains(&p.bpm);
    // Sections of whole tempo keep the older form, which other builds read.
    let classic = tempo.iter().all(|p| whole(p) && !p.ramp)
        && meter.iter().all(|m| m.2 == 4 && m.1 <= 16)
        && tempo.len() + meter.len() + breaks.len() <= MAX_SECTIONS;
    if classic {
        sections(s, song, &tempo, &meter, &breaks)?;
    } else {
        curve(s, &tempo, &meter, &breaks, report)?;
    }
    let clock = Clock::of(s);
    flags(s, song, &clock, report);
    Ok(clock)
}
fn curve(
    s: &mut Session,
    tempo: &[Pace],
    meter: &[(f64, u8, u8)],
    breaks: &[f64],
    report: &mut Report,
) -> Result<()> {
    let mut meters = vec![tempo::Meter {
        at: 0,
        over: 4,
        under: 4,
    }];
    let mut marks: Vec<(f64, Option<(u8, u8)>)> =
        meter.iter().map(|m| (m.0, Some((m.1, m.2)))).collect();
    let breaks = breaks.iter().filter(|b| b.is_finite());
    marks.extend(breaks.map(|b| (b.max(0.), None)));
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (beat, new) in marks {
        let last = meters[meters.len() - 1];
        let (over, under) = new.unwrap_or((last.over, last.under));
        let mut at = tempo::parts(beat);
        // Places in files are rounded. A bar line close by is the one meant.
        let near = (at - last.at + last.bar() / 2) / last.bar() * last.bar() + last.at;
        if near.abs_diff(at) < tempo::QUARTER / 500 {
            at = near;
        }
        let m = tempo::Meter { at, over, under };
        if at == last.at {
            meters.pop();
        }
        meters.push(m);
    }
    if meters.len() > tempo::MAX_METERS {
        report.lost(format!(
            "Time signatures after the first {}",
            tempo::MAX_METERS
        ));
        meters.truncate(tempo::MAX_METERS);
    }
    s.set_tempo_map(&points(tempo), &meters)
}
fn sections(
    s: &mut Session,
    song: &Song,
    tempo: &[Pace],
    meter: &[(f64, u8, u8)],
    breaks: &[f64],
) -> Result<()> {
    // Everything that begins a section, with what is known there, and whether
    // it does so even if it changes nothing.
    let mut marks: Vec<(f64, Option<Bpm>, Option<u8>, bool)> = vec![];
    marks.extend((tempo.iter()).map(|p| (p.beat, Some(p.bpm.into()), None, false)));
    marks.extend(meter.iter().map(|m| (m.0, None, Some(m.1), false)));
    let breaks = breaks.iter().filter(|b| b.is_finite());
    marks.extend(breaks.map(|b| (*b, None, None, true)));
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    s.bpm = tempo[0].bpm.into();
    s.meter = meter
        .iter()
        .take_while(|m| m.0 < 1e-6)
        .last()
        .map_or(4, |m| m.1);
    let (mut bpm, mut bar) = (s.bpm, s.meter);
    for (beat, new_bpm, new_bar, fresh) in marks {
        (bpm, bar) = (new_bpm.unwrap_or(bpm), new_bar.unwrap_or(bar));
        if beat < 1e-6 {
            continue;
        }
        let frame = Clock::of(s).frame(beat).round() as u64;
        let now = s.section(frame);
        // A time signature that comes in the middle of a bar begins a new one.
        let bars = now.gone(frame as f64) / now.measure();
        let fresh = fresh || new_bar.is_some() && (bars - bars.round()).abs() > 1e-3;
        let idle = (now.bpm, now.meter) == (bpm, bar) && (!fresh || now.frame == frame);
        if idle || frame == 0 || frame >= MAX_FRAMES {
            continue;
        }
        s.timing(Marker {
            frame,
            bpm,
            meter: bar,
        })?;
    }
    if let Some(own) = song.exact.as_ref().map(|x| &x.sections) {
        // Only TrackCraft has sections that change nothing.
        let turns = |all: &[Marker]| {
            let mut now = (s.bpm, s.meter);
            let mut out = all.to_vec();
            out.retain(|m| std::mem::replace(&mut now, (m.bpm, m.meter)) != (m.bpm, m.meter));
            out
        };
        if timing::valid(own) && turns(own) == turns(&s.markers) {
            s.markers.clone_from(own);
        }
    }
    Ok(())
}
/// A comment as the file has it, or as it was here if the file only lost what
/// it cannot say.
pub fn note(read: &str, own: Option<&String>) -> String {
    if let Some(own) = own.filter(|own| remark(own) == remark(read)) {
        return own.clone();
    }
    remark(read)
}
/// A comment without what a file cannot hold.
pub fn remark(text: &str) -> String {
    let kept = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let short: String = text.chars().filter(kept).collect();
    short.chars().take(range::Info::LONGEST).collect()
}
/// The named places of a song as markers.
pub fn flags(s: &mut Session, song: &Song, clock: &Clock, report: &mut Report) {
    let label = |name: &str| -> String {
        let plain: String = name.chars().filter(|c| !c.is_control()).collect();
        plain.trim().chars().take(80).collect()
    };
    for (beat, key) in song
        .keys
        .iter()
        .take(MAX_EVENTS)
        .filter(|k| k.0.is_finite())
    {
        let frame = clock.frame(*beat).round().clamp(0., MAX_FRAMES as f64) as u64;
        if s.tonal.at(frame) != *key && s.tonal.change(frame, *key).is_err() {
            report.lost(format!("Key changes after the first {}", key::MAX_MARKS));
            break;
        }
    }
    let own = song.exact.as_ref().map_or(&[][..], |x| &x.cues);
    for (i, (beat, name)) in song.cues.iter().enumerate() {
        if s.cues.len() == range::MAX_FLAGS || i == MAX_EVENTS {
            report.lost(format!("Markers after the first {}", s.cues.len()));
            break;
        }
        if !beat.is_finite() {
            continue;
        }
        let frame = clock.frame(*beat).round().clamp(0., MAX_FRAMES as f64) as u64;
        let name = label(name);
        let kept = own.iter().find(|f| f.frame == frame);
        let kept = kept.filter(|f| label(&f.name) == name && f.name.chars().count() <= 80);
        let name = kept.map_or(name, |f| f.name.clone());
        match s.cues.binary_search_by_key(&frame, |f| f.frame) {
            Ok(k) if s.cues[k].name == name => {}
            Ok(_) => report.lost(format!("Marker {name:?}, where another one is already")),
            Err(k) => {
                let said = song.remarks.iter().find(|r| r.0 == *beat);
                let said = said.map_or("", |r| &r.1);
                let comment = note(said, kept.map(|f| &f.comment));
                let hue = song.hues.iter().find(|h| h.0 == *beat);
                let flag = range::Flag {
                    frame,
                    name,
                    comment,
                    color: hue.map_or(0, |h| h.1),
                };
                s.cues.insert(k, flag);
            }
        }
    }
}

// ---------------------------------------------------------------- build

/// Gives the audio of a file in the archive or folder, at 48 kHz.
pub type Fetch<'a> = dyn FnMut(&str) -> Result<Arc<Media>> + 'a;

pub struct Builder<'a> {
    pub fetch: &'a mut Fetch<'a>,
    pub progress: &'a Progress,
    pub report: &'a mut Report,
    /// Clips made so far.
    pub pieces: usize,
}
/// One clip on its way, and the slot it goes to.
struct Job {
    piece: Piece,
    slot: Option<usize>,
}
impl Job {
    /// Quarter notes of the project in one of the notes, which our own files
    /// know. Notes of others are written in those of the project.
    fn pace(&self, bpm: Bpm, map: &[Section]) -> f64 {
        let own = self.piece.exact.as_ref().filter(|_| self.slot.is_none());
        own.map_or(1., |c| c.beats_in_one(bpm, map))
    }
    /// The content it needs, from the first to the last moment.
    fn window(&self) -> (f64, f64) {
        let p = &self.piece;
        if self.slot.is_none() {
            return match p.cycle {
                Some((a, b)) => (a.min(p.from), b),
                None => (p.from, p.from + p.len),
            };
        }
        let (a, b) = p.cycle.unwrap_or((p.from, p.from + p.len));
        let lo = p.begin.unwrap_or(p.from).min(a).min(p.from);
        let hi = match (p.stop, p.cycle) {
            (Some(stop), Some(_)) => stop.max(b),
            (Some(stop), None) => stop,
            _ => b,
        };
        (lo, hi.max(p.from))
    }
}

fn fold(points: &[(f64, f64, Shape)], at: impl Fn(f64) -> f64) -> Vec<Point> {
    let mut out: Vec<Point> = vec![];
    for &(t, v, shape) in points {
        let frame = at(t).round();
        if !frame.is_finite() || !v.is_finite() || frame > MAX_FRAMES as f64 {
            continue;
        }
        let v = v.clamp(0., 1.) as f32;
        let mut p = Point::new(frame.max(0.) as u64, v, shape);
        if let Some(last) = out.last() {
            // Two values at one place are a jump. Everything else is in order.
            if p.at < last.at || p.at == last.at && last.value == p.value {
                continue;
            }
            p.at = p.at.max(last.at + 1);
        }
        out.push(p);
    }
    out
}
/// Bent segments as short straight ones, for formats without them. Other
/// segments stay as they are.
pub fn straight(points: &[Point]) -> Vec<Point> {
    const PARTS: u64 = 16;
    let mut out: Vec<Point> = vec![];
    for (i, p) in points.iter().enumerate() {
        if let (Shape::Smooth(..), Some(next)) = (p.shape, points.get(i + 1)) {
            out.extend(eased(p, next, PARTS));
            continue;
        }
        let (Shape::Curve(bend), Some(next)) = (p.shape, points.get(i + 1)) else {
            let shape = match p.shape {
                Shape::Curve(_) | Shape::Smooth(..) => Shape::Linear,
                shape => shape,
            };
            out.push(Point { shape, ..*p });
            continue;
        };
        // Even steps in time, and even steps in value where it moves fast.
        let span = next.at - p.at;
        let weight = (6. * f64::from(bend)).xexp2();
        let even = (1..PARTS).map(|k| k as f64 / PARTS as f64);
        let mut at: Vec<u64> = even
            .flat_map(|y| [y, y * weight / (1. - y + y * weight)])
            .map(|t| p.at + (t * span as f64) as u64)
            .collect();
        at.push(p.at);
        at.sort_unstable();
        at.dedup();
        at.retain(|at| *at < next.at);
        out.extend(at.into_iter().map(|at| {
            let v = automation::value(points, at).unwrap_or(p.value);
            Point::new(at, v, Shape::Linear)
        }));
    }
    out
}
/// An S as short straight lines: even steps in time and in value.
fn eased(p: &Point, next: &Point, parts: u64) -> Vec<Point> {
    let pair = [*p, *next];
    let read = |at| automation::value(&pair, at).unwrap_or(p.value);
    let span = next.at - p.at;
    let rising = next.value >= p.value;
    let mut at = vec![p.at];
    for k in 1..parts {
        at.push(p.at + (k as f64 / parts as f64 * span as f64) as u64);
        let goal = p.value + (next.value - p.value) * k as f32 / parts as f32;
        // It only rises or only falls.
        let (mut low, mut high) = (p.at, next.at);
        while low + 1 < high {
            let middle = low + (high - low) / 2;
            match (read(middle) < goal) == rising {
                true => low = middle,
                false => high = middle,
            }
        }
        at.push(low);
    }
    at.sort_unstable();
    at.dedup();
    at.retain(|at| *at < next.at);
    let line = |at| Point::new(at, read(at), Shape::Linear);
    at.into_iter().map(line).collect()
}
/// A switch as the moments where it turns, which is all that formats with
/// switches can say.
pub fn switched(points: &[Point]) -> Vec<Point> {
    let on = |at: u64| automation::value(points, at).is_some_and(|v| v >= 0.5);
    let mut out: Vec<Point> = vec![];
    let mut put = |at: u64| {
        let v = f32::from(u8::from(on(at)));
        if out.last().is_none_or(|l| l.value != v) {
            out.push(Point::new(at, v, Shape::Hold));
        }
    };
    for (i, p) in points.iter().enumerate() {
        put(p.at);
        let Some(next) = points.get(i + 1) else { break };
        // A segment only rises or only falls, so it turns once at most.
        let (mut a, mut b) = (p.at, next.at);
        while b - a > 1 {
            let mid = a + (b - a) / 2;
            if on(mid) == on(p.at) {
                a = mid;
            } else {
                b = mid;
            }
        }
        put(b);
    }
    out
}
/// Whether a file still says what we wrote.
fn same(param: &Param, read: &[Point], own: &[Point]) -> bool {
    let own = match param {
        Param::Mute => switched(own),
        _ => straight(own),
    };
    read.len() == own.len()
        && read.iter().zip(&own).all(|(a, b)| {
            a.at.abs_diff(b.at) <= 1 && (a.value - b.value).abs() < 1e-5 && a.shape == b.shape
        })
}

impl Builder<'_> {
    pub fn build(mut self, song: Song) -> Result<Session> {
        let mut s = Session::default();
        let clock = settle(&mut s, &song, self.report)?;
        self.build_on(&mut s, &clock, song)?;
        ensure!(
            !s.tracks.is_empty(),
            "There is nothing in this project that TrackCraft can play"
        );
        Ok(s)
    }
    /// Add everything but the tempo map to a project.
    pub fn build_on(&mut self, s: &mut Session, clock: &Clock, song: Song) -> Result<()> {
        let exact = song.exact.clone();
        if let Some(x) = exact
            .as_ref()
            .filter(|x| x.play.valid() && x.launcher.valid() && matches!(x.quantum, 0 | 1 | 2 | 4))
        {
            (s.play, s.quantum) = (x.play, x.quantum);
            s.launcher = x.launcher.clone();
        }
        if let Some(x) = &exact {
            let level = |l: &f32| (0. ..=2.).contains(l);
            if let Some((first, rest)) = x.levels.split_first() {
                if x.levels.len() <= MAX_GROUPS && x.levels.iter().all(level) {
                    (s.bus_gain, s.extra_groups) = (*first, rest.to_vec());
                }
            }
            if x.info.valid() {
                s.info = x.info.clone();
            }
            if x.desk.valid() {
                s.routing.master = x.desk.clone();
            }
            if control::valid(&x.mappings) {
                s.mappings.clone_from(&x.mappings);
            }
            if x.globals.valid() {
                s.globals.clone_from(&x.globals);
            }
            if x.tonal.valid() {
                s.tonal.clone_from(&x.tonal);
            }
            s.stretching = x.stretching;
            s.chosen = x.rate;
            if x.strands.valid() {
                s.strands.clone_from(&x.strands);
            }
            if x.stems.valid() {
                s.stems.clone_from(&x.stems);
            }
        }
        if let Some(v) = song.master {
            if v > 1.5 {
                self.report
                    .rough("The master level was too high and is now +3.5 dB");
            }
            s.master = v.clamp(0., 1.5) as f32;
        }
        // Scenes without names or colours at the end are not in every file.
        let plain = |x: &Scene| *x == Scene::default();
        let own = &s.launcher.scenes;
        // What comes after a scene is not in the file.
        let like = |own: &Scene, read: &Scene| {
            (&own.name, own.color, remark(&own.comment))
                == (&read.name, read.color, read.comment.clone())
        };
        let known = own.len() >= song.scenes.len()
            && own.iter().zip(&song.scenes).all(|(a, b)| like(a, b))
            && own[song.scenes.len()..].iter().all(plain);
        if !known && !song.scenes.iter().all(plain) {
            let mut scenes = song.scenes.clone();
            if scenes.len() > launcher::MAX_SCENES {
                scenes.truncate(launcher::MAX_SCENES);
                self.report
                    .lost(format!("Scenes after the first {}", launcher::MAX_SCENES));
            }
            for (x, own) in scenes.iter_mut().zip(own) {
                if like(own, x) {
                    x.clone_from(own);
                }
            }
            s.launcher.scenes = scenes;
        }
        // Buses first, so that everything can refer to them.
        let mut places: Vec<Place> = vec![];
        for strip in &song.strips {
            places.push(self.bus(s, strip, exact.as_ref())?);
        }
        let mut lines: Vec<(usize, Owner, Vec<usize>)> = vec![];
        for (i, strip) in song.strips.iter().enumerate() {
            if !matches!(places[i], Place::Tracks(..)) {
                if let Place::Bus(id) = places[i] {
                    lines.push((i, Owner::Bus(id), vec![]));
                }
                continue;
            }
            self.progress.step(0)?;
            let from = s.tracks.len();
            match self.strip(s, strip, clock) {
                Ok(()) => {}
                Err(e) if self.progress.cancelled() => return Err(e),
                Err(e) => {
                    s.tracks.truncate(from);
                    self.report.lost(format!("Track {:?}: {e:#}", strip.name));
                }
            }
            let made: Vec<usize> = (from..s.tracks.len()).collect();
            for &t in &made {
                lines.push((i, Owner::Track(t), self.gear(s, t, strip)));
            }
            places[i] = Place::Tracks(made);
        }
        if exact.is_none() {
            // Nobody knows any more which track or bus had which number.
            let mut lost = 0;
            s.taps_mut(&mut |t| {
                // An input and the chain of the device itself are what they were.
                let far = |t: &mut Tap| {
                    matches!(t.key, routing::Key::Track(_) | routing::Key::Bus(_))
                };
                lost += usize::from(t.take_if(far).is_some());
            });
            if lost > 0 {
                self.report
                    .lost("What devices listened to, as its other end is not known");
            }
            for t in &mut s.tracks {
                let rigs = t.lane.rig.iter_mut().flat_map(|r| &mut r.cells);
                rigs.for_each(|c| c.lane.forget_others());
            }
        }
        self.route(s, &song, &places);
        self.folders(s, &song, &places, exact.as_ref());
        self.modulators(s, exact.is_some());
        for (i, owner, gear) in lines {
            self.curves(s, owner, &song.strips[i], &places, &gear, clock)?;
        }
        if let Some(x) = &exact {
            self.arrange(s, &song, &places, x);
        }
        s.settle_folders();
        s.conform()?;
        if routing::check(s).is_err() {
            // Sidechains can close a loop that outputs and sends do not.
            for t in &mut s.tracks {
                t.lane.routing.dynamics.key = routing::Key::None;
                t.lane.modular.relisten(|_| 0);
                let posts = t.lane.sequence.iter_mut().map(|q| &mut q.fx);
                posts.for_each(|c| c.relisten(|_| 0));
                let rigs = t.lane.rig.iter_mut().flat_map(|r| &mut r.cells);
                rigs.for_each(|c| c.lane.forget_others());
            }
            s.taps_mut(&mut |t| *t = None);
            for b in &mut s.routing.buses {
                b.dynamics.key = routing::Key::None;
            }
            self.report
                .lost("Sidechain keys, which fed back into themselves");
        }
        for l in s.listeners().iter().filter(|l| !l.shared) {
            let name = s.listener_name(l.who);
            self.report
                .of(Fate::Kept, "What devices listen to, which only TrackCraft can store", &name);
        }
        check(s)
    }

    fn bus(&mut self, s: &mut Session, strip: &Strip, exact: Option<&Exact>) -> Result<Place> {
        match strip.role {
            Role::Track => return Ok(Place::Tracks(vec![])),
            Role::Folder { bus: false } => return Ok(Place::Gone),
            _ => {}
        }
        if let Some(&n) = exact
            .and_then(|x| x.groups.get(&strip.key))
            .filter(|n| usize::from(**n) < MAX_GROUPS)
        {
            let gain = strip.volume.clamp(0., 2.) as f32;
            match n {
                0 => s.bus_gain = gain,
                n => {
                    let n = usize::from(n);
                    if s.extra_groups.len() < n {
                        s.extra_groups.resize(n, 1.);
                    }
                    s.extra_groups[n - 1] = gain;
                }
            }
            return Ok(Place::Group(n));
        }
        if s.routing.buses.len() == routing::MAX_BUSES {
            self.report.rough(match strip.role {
                Role::Folder { .. } => format!(
                    "There can be {} buses, so folder {:?} has none and its level is lost",
                    routing::MAX_BUSES,
                    strip.name
                ),
                _ => format!(
                    "There can be {} buses, so {:?} was left out of the way of its tracks",
                    routing::MAX_BUSES,
                    strip.name
                ),
            });
            return Ok(Place::Gone);
        }
        let id = s.routing.add(&strip.name)?;
        let free = |id: u16| id != 0 && s.routing.index(id).is_none();
        let own = exact.and_then(|x| x.buses.get(&strip.key));
        let id = match own.filter(|b| free(b.id)) {
            Some(own) => own.id,
            None => id,
        };
        let b = s.routing.buses.last_mut().context("Missing bus")?;
        b.id = id;
        // A folder and its bus may have come to different names.
        let title = exact.and_then(|x| x.folder(&strip.key));
        let title = title.map(|f| &f.name).or(own.map(|b| &b.name));
        if let (Some(own), Some(title)) = (own, title) {
            if clean(title) == strip.name {
                b.name.clone_from(&own.name);
            }
        }
        if let Some(own) = own {
            (b.safe, b.cue, b.side, b.off) = (own.safe, own.cue, own.side, own.off);
        }
        b.off |= strip.off;
        b.comment = note(&strip.comment, own.map(|b| &b.comment));
        b.gain = strip.volume.clamp(0., 2.) as f32;
        b.pan = strip.pan.clamp(-1., 1.) as f32;
        (b.mute, b.solo) = (strip.mute, strip.solo);
        if strip.volume > 2. {
            self.report
                .rough(format!("The level of {:?} is now +6 dB", strip.name));
        }
        for g in &strip.gear {
            let done = match &g.what {
                What::Own(Unit::Sound, state) => rack::effects(state, g.on).map(|p| b.effects = p),
                What::Own(Unit::Sidechain, state) => rack::dynamics(state).map(|d| b.dynamics = d),
                What::Own(Unit::Modulators, state) => {
                    rack::modulators(state).map(|m| b.modulation = m)
                }
                What::Module(m, _) => {
                    b.effects.enabled = true;
                    let mut m = m.clone();
                    m.on = g.on;
                    let last = b.effects.len().checked_sub(1);
                    b.effects.insert(last, m).map(drop)
                }
                What::Plugin(p) if p.instrument() => {
                    Err(anyhow::anyhow!("an instrument cannot stand on a bus"))
                }
                What::Plugin(p) => {
                    b.effects.enabled = true;
                    let mut m = sound::Module::host((**p).clone());
                    (m.on, m.off) = (g.on, g.off);
                    let last = b.effects.len().checked_sub(1);
                    b.effects.insert(last, m).map(drop)
                }
                _ => Err(anyhow::anyhow!("it is part of another program")),
            };
            if let Err(e) = done {
                self.report.of(
                    Fate::Dropped,
                    format!("Devices were left out, because {e:#}"),
                    format!("{} on {}", g.name, strip.name),
                );
            }
        }
        let clips = strip.clips.len() + strip.slots.len();
        if clips > 0 {
            self.report.lost(format!(
                "{clips} clips on {:?}, which is a bus here",
                strip.name
            ));
        }
        Ok(Place::Bus(id))
    }

    /// The tracks that one track of the file needs: one for its notes and one
    /// for its audio, and more where a limit is reached.
    fn strip(&mut self, s: &mut Session, strip: &Strip, clock: &Clock) -> Result<()> {
        let (mut notes, mut audio) = (vec![], vec![]);
        let mut put = |job: Job| match job.piece.body {
            Body::Notes(_) => notes.push(job),
            Body::Audio(_) | Body::Events(_) => audio.push(job),
        };
        let mut all = true;
        // Clips of notes loop by themselves.
        let phrased = Self::phrased(strip);
        for p in &strip.clips {
            if phrased && matches!(p.body, Body::Notes(_)) {
                self.pieces += 1;
                put(Job {
                    piece: p.clone(),
                    slot: None,
                });
                continue;
            }
            // So do those that hold events.
            if let Body::Events(e) = &p.body {
                self.pieces += 1 + e.list.len();
                ensure!(
                    self.pieces <= MAX_PIECES,
                    "The project has more clips than can be used"
                );
                put(Job {
                    piece: p.clone(),
                    slot: None,
                });
                continue;
            }
            let (pieces, whole) = p.unrolled();
            all &= whole;
            self.pieces += pieces.len();
            ensure!(
                self.pieces <= MAX_PIECES,
                "The project has more clips than can be used"
            );
            pieces
                .into_iter()
                .for_each(|piece| put(Job { piece, slot: None }));
        }
        if !all {
            self.report.rough(format!(
                "Loops on {:?} end after {MAX_REPEATS} rounds",
                strip.name
            ));
        }
        for (scene, piece) in &strip.slots {
            put(Job {
                piece: piece.clone(),
                slot: Some(*scene),
            });
        }
        let name: String = clean(&strip.name);
        let played = has_instrument(strip);
        // Files may say that a track could have notes although it has none.
        let keyed = !notes.is_empty() || played || strip.notes && audio.is_empty();
        let from = s.tracks.len();
        if keyed {
            self.notes(s, strip, &name, notes, clock)?;
        }
        if keyed && audio.is_empty() {
            return Ok(());
        }
        let keys = s.tracks.split_off(from);
        self.audio(s, &name, strip, audio, clock)?;
        if keys.is_empty() {
            return Ok(());
        }
        // Both are on one track, and what does not fit follows it.
        let mut sounds = s.tracks.split_off(from).into_iter();
        let mut keys = keys.into_iter();
        if let Some((mut t, audio)) = keys.next().zip(sounds.next()) {
            t.join_kinds(audio, s.pace())?;
            let order = strip.clips.iter().map(|p| match p.body {
                Body::Notes(_) => mixed::Kind::Notes,
                _ => mixed::Kind::Audio,
            });
            t.order_kinds(strip.extra.as_ref().map(|_| order.collect()));
            s.tracks.push(t);
        }
        s.tracks.extend(keys.chain(sounds));
        ensure!(s.tracks.len() <= MAX_TRACKS, "There are too many tracks");
        Ok(())
    }

    fn notes(
        &mut self,
        s: &mut Session,
        strip: &Strip,
        name: &str,
        jobs: Vec<Job>,
        clock: &Clock,
    ) -> Result<()> {
        let mut player = Player::plain(usual(s, &jobs, clock));
        let mut own = false;
        let mut other = None;
        for g in &strip.gear {
            match &g.what {
                What::Own(Unit::Instrument, state) => match Player::read(state) {
                    Ok(p) => (player, own) = (p, true),
                    Err(e) => self
                        .report
                        .lost(format!("The instrument of {name:?}: {e:#}")),
                },
                What::Own(Unit::NoteFx, _) | What::Own(..) | What::Module(..) => {}
                What::Plugin(p) if p.instrument() => own = true,
                What::Plugin(_) => {}
                What::Unknown => other = other.or(Some(g.name.clone())),
            }
        }
        for g in &strip.gear {
            if let What::Own(Unit::NoteFx, state) = &g.what {
                let chain = state.get("chain").cloned().unwrap_or(Value::Null);
                let chain = serde_json::from_value::<notefx::Chain>(chain);
                match chain.ok().filter(|c| c.valid()) {
                    Some(c) => player.seq.fx = c,
                    None => self.report.lost(format!("The note effects of {name:?}")),
                }
            }
        }
        if !own {
            let mut tones = jobs.iter().filter_map(|j| match &j.piece.body {
                Body::Notes(n) => Some(n.iter()),
                _ => None,
            });
            let word = name.to_lowercase();
            let drums = tones.clone().flatten().next().is_some()
                && tones.all(|mut n| n.all(|t| t.channel == 9))
                || ["drum", "kit", "perc"].iter().any(|w| word.contains(w));
            if drums {
                player.seq.instrument = Instrument::Drums;
            } else if let Some(p) = strip.program {
                player.program(p);
                self.report
                    .rough("Programs of MIDI files play the closest built-in sounds");
            }
            player.seq.program = strip.program;
            if let Some(other) = other {
                self.report.rough(format!(
                    "{other:?} is not available here. {name:?} plays a built-in sound"
                ));
            }
        }
        let bank = player
            .samples
            .iter()
            .map(|f| (self.fetch)(f))
            .collect::<Result<Vec<_>>>()?;
        let source = match (&player.source, player.seq.sample) {
            (Some(f), Some(sample)) => {
                let media = (self.fetch)(f)?;
                ensure!(media.frames == sample.len, "Its sample has another length");
                media.samples(0, sample.len)?
            }
            (_, Some(_)) => bail!("Its sample is missing"),
            _ => vec![],
        };
        let mut rest = jobs;
        let mut part = 1;
        let phrased = Self::phrased(strip);
        loop {
            let (now, later) = match phrased {
                true => (None, vec![]),
                false => {
                    let (now, later) = self.fit(&player, std::mem::take(&mut rest), clock)?;
                    (Some(now), later)
                }
            };
            let name = match part {
                1 => name.to_string(),
                n => format!("{} {n}", name.chars().take(74).collect::<String>()),
            };
            let later = match now {
                Some(now) => {
                    self.one_of_notes(s, strip, &name, &player, now, &bank, &source, clock)?;
                    later
                }
                None => {
                    let jobs = std::mem::take(&mut rest);
                    self.clips_of_notes(s, strip, &name, &player, jobs, &bank, &source, clock)?
                }
            };
            if later.is_empty() {
                break;
            }
            if part == 1 {
                self.report.rough(format!(
                    "{:?} has more notes than one track holds and goes on in others",
                    strip.name
                ));
            }
            ensure!(s.tracks.len() < MAX_TRACKS, "There are too many tracks");
            (rest, part) = (later, part + 1);
        }
        Ok(())
    }
    /// As many clips as one track can hold, and what is left.
    fn fit(&mut self, player: &Player, jobs: Vec<Job>, clock: &Clock) -> Result<Fitted> {
        let bpm = player.seq.bpm;
        let mut out = Music {
            sets: vec![],
            clips: vec![],
            bars: 0,
            count: 0,
        };
        // What rings on from one set of notes must not reach the next one.
        let ring = Session::default().ring_bars(player)?;
        let most = (MAX_MEDIA as f64 / Sequence::new(bpm, 1).frames() as f64) as u32;
        let most = most.saturating_sub(1).clamp(1, MAX_BARS);
        let mut later = vec![];
        for job in jobs {
            let mut set = score(&job, &clock.of_notes(bpm, &job), bpm, player.swing);
            if set.end.div_ceil(BAR) > most || set.notes.len() > MAX_NOTES {
                // Leave out what the clip does not play.
                set.trim();
            }
            let bars = set.end.div_ceil(BAR).max(1);
            let last = out.sets.len().saturating_sub(1);
            let mut same = out.sets.iter_mut().enumerate();
            // Nothing lies behind the last notes yet, so that a clip may show
            // more of what follows them than the clips before it.
            let same = same.find(|(k, (base, known))| {
                let more = *k == last && *base + bars <= most;
                known.notes == set.notes && (more || set.end <= known.end.next_multiple_of(BAR))
            });
            let at = match same {
                Some((_, (base, known))) => {
                    known.end = known.end.max(set.end);
                    out.bars = out.bars.max(*base + bars);
                    *base
                }
                None => {
                    let base = match out.bars {
                        0 => 0,
                        n => n + ring,
                    };
                    if bars > most || set.notes.len() > MAX_NOTES {
                        self.report.lost(format!(
                            "Clip {:?}, which is longer than a track of notes can be",
                            job.piece.name
                        ));
                        continue;
                    }
                    if base + bars > most || out.count + set.notes.len() > MAX_NOTES {
                        later.push(job);
                        continue;
                    }
                    out.bars = base + bars;
                    out.count += set.notes.len();
                    out.sets.push((base, set.clone()));
                    base
                }
            };
            out.clips.push((job, at, set));
        }
        Ok((out, later))
    }
    #[allow(clippy::too_many_arguments)]
    fn one_of_notes(
        &mut self,
        s: &mut Session,
        strip: &Strip,
        name: &str,
        player: &Player,
        music: Music,
        bank: &bank::Bank,
        source: &[f32],
        clock: &Clock,
    ) -> Result<()> {
        let mut seq = player.seq.clone();
        let single = music.sets.len() <= 1;
        let bars = music.bars.max(1);
        seq.bars = if single { seq.bars.max(bars) } else { bars };
        let extra = strip.extra.as_ref();
        for (base, set) in &music.sets {
            seq.notes.extend(set.notes.iter().map(|n| Note {
                tick: n.tick + base * BAR,
                ..*n
            }));
        }
        if let Some(x) = extra.filter(|_| single) {
            let end = seq.ticks();
            let known = |n: &&Note| n.tick.saturating_add(n.len) <= end;
            let hidden = x.hidden.iter().filter(known).copied();
            seq.notes.extend(hidden);
            for (tick, key, own) in &x.feel {
                for n in &mut seq.notes {
                    let here = (n.tick, n.key) == (*tick, *key) && own.valid();
                    if here && alike(&n.expression, own) {
                        n.expression = *own;
                    }
                }
            }
            for (tick, key, ops) in &x.ops {
                for n in &mut seq.notes {
                    if (n.tick, n.key) == (*tick, *key) && ops.valid() {
                        n.ops = *ops;
                    }
                }
            }
        }
        seq.tidy();
        ensure!(
            seq.valid(),
            "its notes are outside of what TrackCraft holds"
        );
        let classic = !player.pattern.is_empty()
            && player.seq.bars == 1
            && Sequence::from_bar(seq.bpm, &player.pattern).notes == seq.notes;
        let mut t = if classic {
            session_synth(player, seq.bpm)?
        } else if seq.patch.is_some() {
            let mut t = sequence::instrument_track(name.into(), seq, player.swing, bank.clone())?;
            // The synthesizer that it goes back to without the patch.
            t.lane.voice = player.voice;
            t
        } else {
            sequence_track(name.into(), seq, player.voice, player.swing, source)?
        };
        t.lane.name = name.into();
        let bpm = t.sequence()?.bpm;
        let whole = t.source_frames();
        t.lane.clips.clear();
        let mut slots: Vec<(usize, Clip)> = vec![];
        for (job, base, set) in music.clips {
            let (p, written) = (&job.piece, &clock.of_notes(bpm, &job));
            let frame = |bar: u32| Sequence::new(bpm, bar.max(1)).frames() * u64::from(bar > 0);
            let zero = frame(base) as f64 + set.pad;
            let media = |c: f64| zero + set.local(c, written);
            let (lo, hi) = job.window();
            let offset = (media(lo).round().max(0.) as u64).min(whole - 1);
            let len = match job.slot {
                None if clock.curve().is_none() => span(clock, p.at, p.len),
                _ => (media(hi) - media(lo)).round().max(1.) as u64,
            };
            let mut c = Clip {
                start: frame_of(clock, p.at),
                offset,
                len: len.min(whole - offset),
                silent: p.silent,
                comment: p.comment.clone(),
                ..Clip::default()
            };
            if job.slot.is_some() {
                c.start = 0;
            }
            dress(&mut c, &job, media, written, whole);
            c.curves = self.inner(s, strip, p, media);
            if let Some(map) = clock.1.as_ref().filter(|_| job.slot.is_none()) {
                c.settle(bpm, job.pace(bpm, map), player.swing, map);
            }
            if let Some(x) = &p.exact {
                let room = t.room(&c);
                adopt(&mut c, x, room, job.slot.is_some());
            }
            match job.slot {
                Some(i) => slots.push((i, c)),
                None => t.lane.clips.push(c),
            }
        }
        self.finish(s, t, strip, slots)
    }

    fn audio(
        &mut self,
        s: &mut Session,
        name: &str,
        strip: &Strip,
        jobs: Vec<Job>,
        clock: &Clock,
    ) -> Result<()> {
        let mut rest = jobs;
        let mut part = 1;
        loop {
            // Files one after another, as far as a track can hold them.
            let mut files: Vec<(String, u64, Arc<Media>)> = vec![];
            let mut end = 0;
            let (mut now, mut later) = (vec![], vec![]);
            let mut missing: std::collections::HashSet<String> = Default::default();
            'jobs: for job in rest {
                let mut more: Vec<(String, u64, Arc<Media>)> = vec![];
                let mut last = end;
                for file in Self::needs(&job.piece) {
                    if files.iter().chain(&more).any(|f| f.0 == *file) || missing.contains(file) {
                        continue;
                    }
                    let media = match (self.fetch)(file) {
                        Ok(m) => m,
                        Err(e) if self.progress.cancelled() => return Err(e),
                        Err(e) => {
                            let name = file.rsplit('/').next().unwrap_or_default();
                            self.report.of(
                                Fate::Dropped,
                                format!("Audio was left out, because {e:#}"),
                                name,
                            );
                            missing.insert(file.to_string());
                            continue;
                        }
                    };
                    if last > 0 && last + media.frames > MAX_MEDIA {
                        if files.is_empty() {
                            // Not even a track of its own could hold them all.
                            self.report.lost(format!(
                                "Audio of clip {:?}, which needs more than one track holds",
                                job.piece.name
                            ));
                            continue;
                        }
                        later.push(job);
                        continue 'jobs;
                    }
                    more.push((file.to_string(), last, media.clone()));
                    last += media.frames;
                }
                files.append(&mut more);
                end = last;
                now.push(job);
            }
            let mut t = match &files[..] {
                [] => create(name.into(), |out| {
                    (0..RATE * 4).try_for_each(|_| Ok(out.write_sample(0f32)?))
                })?,
                some => {
                    let parts: Vec<_> = some.iter().map(|f| f.2.clone()).collect();
                    decode::join(name.into(), &parts, self.progress)?
                }
            };
            t.lane.name = match part {
                1 => name.into(),
                n => format!("{} {n}", name.chars().take(74).collect::<String>()),
            };
            self.lay(s, t, strip, now, &files, clock)?;
            if later.is_empty() {
                return Ok(());
            }
            if part == 1 {
                self.report.rough(format!(
                    "{name:?} has more audio than one track holds and goes on in others"
                ));
            }
            ensure!(s.tracks.len() < MAX_TRACKS, "There are too many tracks");
            (rest, part) = (later, part + 1);
        }
    }
    /// Place clips of audio on their track, and stretch what is stretched.
    fn lay(
        &mut self,
        s: &mut Session,
        mut t: Track,
        strip: &Strip,
        jobs: Vec<Job>,
        files: &[(String, u64, Arc<Media>)],
        clock: &Clock,
    ) -> Result<()> {
        t.lane.clips.clear();
        let ours = strip.extra.is_some() && files.len() == 1;
        // The clips are worked on in a project of their own.
        let mut desk = Session {
            bpm: s.bpm,
            meter: s.meter,
            markers: s.markers.clone(),
            tempo: s.tempo.clone(),
            ..Session::default()
        };
        desk.tracks.push(t);
        let mut slots = vec![];
        let mut known: Vec<(Chart, Clip)> = vec![];
        for job in jobs {
            self.progress.step(0)?;
            let p = &job.piece;
            if let Body::Events(e) = &p.body {
                let made = self.whole(s, &mut desk, strip, &job, e, files, &mut known, clock, ours)?;
                match (job.slot, made) {
                    (Some(i), Some(c)) => slots.push((i, c)),
                    (None, Some(c)) => desk.tracks[0].lane.clips.push(c),
                    _ => {}
                }
                continue;
            }
            let Body::Audio(a) = &p.body else { continue };
            let exact = p.exact.as_deref().filter(|_| ours);
            let made = self.stretch(&mut desk, &job, files, &mut known, clock, exact, false)?;
            let Some((mut c, place, start)) = made else {
                continue;
            };
            c.start = start;
            let whole = desk.tracks[0].media.frames;
            let media = self.clothe(&mut c, &place, &job, a, clock, whole);
            c.curves = self.inner(s, strip, p, media);
            if let Some(x) = exact {
                adopt(&mut c, x, whole, job.slot.is_some());
            }
            match job.slot {
                Some(i) => slots.push((i, c)),
                None => desk.tracks[0].lane.clips.push(c),
            }
        }
        let t = desk.tracks.pop().context("Missing track")?;
        self.finish(s, t, strip, slots)
    }

    /// A clip of audio in its place, stretched if it is. The last one is where
    /// it starts. An event gets the pitch curve that events have.
    #[allow(clippy::too_many_arguments)]
    fn stretch(
        &mut self,
        desk: &mut Session,
        job: &Job,
        files: &[(String, u64, Arc<Media>)],
        known: &mut Vec<(Chart, Clip)>,
        clock: &Clock,
        exact: Option<&Clip>,
        event: bool,
    ) -> Result<Option<(Clip, Lay, u64)>> {
        let p = &job.piece;
        let Body::Audio(a) = &p.body else {
            return Ok(None);
        };
        let Some((_, base, media)) = files.iter().find(|f| f.0 == a.file) else {
            return Ok(None);
        };
        let Some(mut place) = lie(job, a, clock, *base, media.frames) else {
            self.report
                .lost(format!("Clip {:?}, which lies outside of its file", p.name));
            return Ok(None);
        };
        if job.slot.is_some() {
            place.clip.start = 0;
        }
        let start = place.clip.start;
        let warp = exact.and_then(|x| x.elastic.as_ref());
        let mut c = place.clip.clone();
        if let Some(chart) = &mut place.chart {
            let held = warp.filter(|w| {
                let whole = exact.is_some_and(|x| {
                    w.valid(x, media.frames)
                        && x.offset + x.len <= media.frames
                        && x.len.abs_diff(chart.anchors[chart.anchors.len() - 1].1) <= 1
                });
                whole && follows(w, exact, chart)
            });
            if let (Some(w), Some(x)) = (held, exact) {
                // The stretched audio is in the file already.
                (c.offset, c.len) = (x.offset, x.len);
                c.elastic = Some(w.clone());
            } else if let Some((_, k)) = known.iter().find(|k| k.0 == *chart) {
                (c.offset, c.len, c.elastic) = (k.offset, k.len, k.elastic.clone());
            } else {
                if chart.style.mode == Mode::Raw && chart.cents != 0 {
                    chart.cents = 0;
                    self.report
                        .rough("Clips that change pitch with speed lost their transposition");
                }
                let lane = &mut desk.tracks[0].lane;
                lane.clips.push(c.clone());
                let last = lane.clips.len() - 1;
                let edits = match event {
                    true => apart(chart),
                    false => vec![Edit::Chart(Box::new(chart.clone()))],
                };
                let made = desk
                    .warped(0, last, &edits, self.progress)
                    .and_then(|d| desk.adopt(d));
                let back = desk.tracks[0].lane.clips.pop().context("Missing clip")?;
                match made {
                    Ok(()) => {
                        c = back;
                        known.push((chart.clone(), c.clone()));
                    }
                    Err(e) if self.progress.cancelled() => return Err(e),
                    Err(e) => self
                        .report
                        .rough(format!("Clip {:?} is not stretched: {e:#}", p.name)),
                }
            }
        } else if let (Some(w), Some(x)) = (warp, exact) {
            // Reversed, or bent in ways the format cannot say. The file
            // plays what was rendered, and the clip can still be edited.
            let inside = x.offset + x.len <= media.frames && w.valid(x, media.frames);
            if inside && (x.offset, x.len) == (c.offset, c.len) {
                c.elastic = Some(w.clone());
            }
        }
        Ok(Some((c, place, start)))
    }

    /// Name, fades and levels of a clip of audio. Returns the media frame of a
    /// moment of its content.
    fn clothe<'c>(
        &mut self,
        c: &mut Clip,
        place: &'c Lay,
        job: &Job,
        a: &Sound,
        clock: &'c Clock,
        whole: u64,
    ) -> impl Fn(f64) -> f64 + use<'c> {
        let p = &job.piece;
        c.silent = p.silent;
        c.comment.clone_from(&p.comment);
        let (offset, end) = (c.offset as f64, (c.offset + c.len) as f64);
        let zero = place.zero;
        let media =
            move |x: f64| (offset + place.time.at(x, clock) - zero).clamp(0., end.max(0.));
        dress(c, job, media, clock, whole);
        c.level.gain = a.gain.clamp(0., level::MAX_GAIN as f64) as f32;
        c.level.pan = a.pan.clamp(-1., 1.) as f32;
        for (what, count, most) in [
            ("Gain points", a.swell.len(), level::MAX_POINTS),
            ("Pitch points", a.bend.len(), elastic::MAX_BENDS),
        ] {
            if count > most {
                self.report
                    .lost(format!("{what} of clip {:?} after the first {most}", p.name));
            }
        }
        if a.swell.iter().any(|p| p.1 > f64::from(MAX_POINT)) {
            self.report
                .rough("Gain curves inside clips reach +12 dB at most");
        }
        for (at, v) in &a.swell {
            let at = media(*at).round() as u64;
            let v = v.clamp(0., MAX_POINT.into()) as f32;
            let points = &mut c.level.envelope;
            if points.last().is_none_or(|p| p.0 < at) && points.len() < level::MAX_POINTS {
                points.push((at, v));
            }
        }
        media
    }

    /// Automation inside a clip. Its targets are settled with the track's.
    fn inner(
        &mut self,
        _: &Session,
        strip: &Strip,
        p: &Piece,
        media: impl Fn(f64) -> f64,
    ) -> Vec<Curve> {
        let mut out = vec![];
        for line in &p.lines {
            let points = fold(&line.points, &media);
            match line.goal {
                Goal::Volume | Goal::Gain => out.push(Curve {
                    param: Param::Gain,
                    label: String::new(),
                    points,
                }),
                Goal::Pan => out.push(Curve {
                    param: Param::Pan,
                    label: String::new(),
                    points,
                }),
                Goal::Gear(g, n) => out.push(Curve {
                    // Replaced once the device is there.
                    param: Param::Plugin {
                        plugin: format!("\0{g}"),
                        id: n as u32,
                    },
                    label: String::new(),
                    points,
                }),
                _ => self.report.lost(format!(
                    "Mute or send automation inside clips of {:?}",
                    strip.name
                )),
            }
        }
        let mut seen: Vec<Param> = vec![];
        out.retain(|c| {
            let new = !c.points.is_empty() && !seen.contains(&c.param);
            seen.push(c.param.clone());
            new
        });
        out
    }

    /// Mixer settings and what else TrackCraft kept, and into the project.
    fn finish(
        &mut self,
        s: &mut Session,
        mut t: Track,
        strip: &Strip,
        slots: Vec<(usize, Clip)>,
    ) -> Result<()> {
        ensure!(s.tracks.len() < MAX_TRACKS, "There are too many tracks");
        let whole = t.source_frames();
        let l = &mut t.lane;
        l.look.color = strip.color.map_or(0, track_hue);
        if strip.extra.is_none() {
            l.clips.sort_by_key(|c| c.start);
        }
        if l.clips.is_empty() {
            let own = strip.extra.as_ref().and_then(|x| x.blank.clone());
            let own = own.filter(|c| c.is_blank() && c.offset < whole && c.start < MAX_FRAMES);
            l.clips.push(own.unwrap_or_else(Clip::blank));
        }
        let bank_kept = strip.extra.as_ref().is_some_and(|x| x.slots.is_some());
        if !slots.is_empty() || bank_kept {
            let kept = strip.extra.as_ref().and_then(|x| x.slots.as_ref());
            let count = slots.iter().map(|x| x.0 + 1).max().unwrap_or(0);
            let count = count
                .max(kept.map_or(0, Vec::len))
                .min(launcher::MAX_SCENES);
            let mut bank = vec![None; count];
            for (i, c) in slots {
                if let Some(slot) = bank.get_mut(i) {
                    *slot = Some(c);
                }
            }
            l.slots = Some(bank);
        } else if strip.extra.is_none() {
            // Nothing was in the launcher, so nothing goes there.
            l.slots = Some(vec![]);
        }
        if strip.volume > 2. {
            self.report
                .rough(format!("The level of {:?} is now +6 dB", strip.name));
        }
        l.volume = strip.volume.clamp(0., 2.);
        l.pan = strip.pan.clamp(-1., 1.);
        (l.mute, l.solo) = (strip.mute, strip.solo);
        l.rest.track = strip.off;
        l.comment = note(
            &strip.comment,
            strip.extra.as_ref().map(|x| &x.lane.comment),
        );
        if let Some(x) = &strip.extra {
            // Every field of a track is named here: a new one has to be read
            // back in one of these places.
            let Lane {
                // From the format's own words and the devices it has.
                volume: _,
                mute: _,
                solo: _,
                modular: _,
                modulation: _,
                sound: _,
                rig: _,
                plugin: _,
                players: _,
                bypass: _,
                chain: _,
                // Whether a track and its devices are deactivated is in the file.
                rest: _,
                comment: _,
                fx: _,
                cutoff: _,
                depth: _,
                pan_depth: _,
                send: _,
                // `curves` compares these with what is in the file.
                curves: _,
                automation: _,
                pan_curve: _,
                // Those of `Extra`, and the nesting in the file.
                clips: _,
                slots: _,
                folder: _,
                name,
                look,
                midi,
                record,
                feed,
                pan,
                period,
                stepped,
                group,
                follow,
                comp_group,
                bus,
                duck,
                routing,
                has_appended_audio,
                effect_print,
                sequence,
                notes,
                voice,
                swing,
                strands,
                stem,
                sweeps,
            } = &x.lane;
            if clean(name) == l.name {
                l.name.clone_from(name);
            }
            if look.valid() {
                let same = |rgb: u32| rgb == hue_rgb(look.color, x.place);
                let color = match strip.color.is_none_or(same) {
                    true => look.color,
                    false => l.look.color,
                };
                l.look = Look { color, ..*look };
            }
            if stemtypes::fits(stem) {
                l.stem.clone_from(stem);
            }
            l.midi = midi.clone();
            l.record = *record;
            if strands.valid() {
                l.strands.clone_from(strands);
            }
            if launcher::sweeps::valid(sweeps) {
                l.sweeps.clone_from(sweeps);
            }
            l.feed = *feed;
            (l.group, l.follow, l.comp_group) = (*group, *follow, *comp_group);
            (l.bus, l.duck) = (*bus, *duck);
            (l.period, l.stepped) = (*period, *stepped);
            // Chains beside audio play samples, too.
            let beside = l.sequence.is_none() && t.bank.is_empty() && !x.samples.is_empty();
            if l.sequence.is_none() && l.notes.is_empty() {
                l.has_appended_audio |= has_appended_audio;
                l.effect_print.clone_from(effect_print);
                if l.has_appended_audio || l.effect_print.is_some() || beside {
                    // The notes it was printed from.
                    l.sequence.clone_from(sequence);
                    l.notes.clone_from(notes);
                    (l.voice, l.swing) = (*voice, *swing);
                }
            }
            l.routing.id = routing.id;
            l.routing.safe = routing.safe;
            (l.routing.cue, l.routing.side) = (routing.cue, routing.side);
            l.routing.dynamics = routing.dynamics;
            if (l.pan - pan).abs() < 1e-9 {
                l.pan = *pan;
            }
            ensure!(
                l.valid_studio_settings()
                    && l.routing.valid()
                    && l.midi.valid()
                    && l.record.valid()
                    && l.comp_group <= 16
                    && edits::valid_notes(&l.notes)
                    && l.sequence.as_ref().is_none_or(Sequence::valid),
                "Invalid track settings"
            );
            if l.has_appended_audio || l.effect_print.is_some() || beside {
                let files = x.samples.iter().take(bank::MAX_SAMPLES);
                let samples: Result<Vec<_>> = files.map(|f| (self.fetch)(f)).collect();
                let samples = samples.unwrap_or_default();
                let frames: Vec<_> = samples.iter().map(|m| m.frames).collect();
                let lanes = l.lanes().into_iter();
                let mut played = lanes.filter_map(|l| l.sequence.as_ref()?.patch.as_ref());
                if played.all(|p| p.fits(&frames)) {
                    t.bank = samples;
                } else {
                    // The audio plays without what it was printed from.
                    (l.sequence, l.notes, l.rig) = (None, vec![], None);
                }
            }
        }
        s.tracks.push(t);
        Ok(())
    }

    /// Restore devices, and tell where each one of the strip went: the place in
    /// the chain for inserts, and the module's number for modules.
    fn gear(&mut self, s: &mut Session, track: usize, strip: &Strip) -> Vec<usize> {
        let mut places = vec![];
        let keyed = s.tracks[track].sequence().is_ok();
        // One effect behind all others stands in the track's own place, as it
        // always did. Any more go among the devices, in their order.
        let effect = |g: &&Gear| matches!(&g.what, What::Plugin(p) if !p.instrument());
        let several = strip.gear.iter().filter(effect).count() > 1;
        for g in &strip.gear {
            let l = &mut s.tracks[track].lane;
            let mut place = 0;
            let done = match &g.what {
                What::Own(unit @ Unit::Insert(_), state) => {
                    place = l.chain.len();
                    let done = rack::restore(l, *unit, g.on, state);
                    if let Some(d) = l.chain.get_mut(place) {
                        d.off = g.off;
                    }
                    done
                }
                What::Own(unit, state) => {
                    match unit {
                        Unit::Instrument => l.rest.instrument = g.off,
                        Unit::Modular => l.rest.patch = g.off,
                        _ => {}
                    }
                    let done = rack::restore(l, *unit, g.on, state);
                    let frames: Vec<_> = s.tracks[track].bank.iter().map(|m| m.frames).collect();
                    let l = &mut s.tracks[track].lane;
                    let lanes = l.lanes().into_iter().skip(1);
                    let mut played = lanes.filter_map(|l| l.sequence.as_ref()?.patch.as_ref());
                    if !played.all(|p| p.fits(&frames)) {
                        l.rig = None;
                        self.report.lost("A container whose samples are missing");
                    }
                    done
                }
                What::Plugin(p) if !p.instrument() && (several || l.plugin.is_some()) => {
                    let mut m = sound::Module::host((**p).clone());
                    (m.on, m.off) = (g.on, g.off);
                    if l.sound.is_empty() {
                        l.sound.enabled = true;
                    }
                    let last = l.sound.len().checked_sub(1);
                    l.sound.insert(last, m).map(|i| {
                        place = l.sound.module(i).map_or(0, |m| m.id.into());
                    })
                }
                What::Plugin(p) => {
                    if l.plugin.is_some() {
                        Err(anyhow::anyhow!("a track here has one instrument"))
                    } else if p.instrument() && !keyed {
                        Err(anyhow::anyhow!("it plays notes, and this track has none"))
                    } else {
                        // Nothing that a file names is run. The user picks the
                        // plug-in and approves it on this computer.
                        let mut own = (**p).clone();
                        if let Some(x) = strip.extra.as_ref().filter(|x| x.remotes.valid()) {
                            own.remotes.clone_from(&x.remotes);
                        }
                        own.held |= g.on && !p.approved();
                        // No number of a module.
                        place = usize::MAX;
                        l.plugin = Some(own);
                        l.rest.plugin = g.off;
                        l.bypass = !g.on || !p.approved();
                        if !p.approved() {
                            self.report.rough(waits(&p.name()));
                        }
                        Ok(())
                    }
                }
                What::Module(m, _) => {
                    let mut m = m.clone();
                    (m.on, m.off) = (g.on, g.off);
                    l.sound.enabled = true;
                    let last = l.sound.len().checked_sub(1);
                    l.sound.insert(last, m).map(|i| {
                        place = l.sound.module(i).map_or(0, |m| m.id.into());
                    })
                }
                What::Unknown => Err(anyhow::anyhow!("it is part of another program")),
            };
            if let Err(e) = done {
                self.report.of(
                    Fate::Dropped,
                    format!("Devices were left out, because {e:#}"),
                    format!("{} on {}", g.name, strip.name),
                );
            }
            places.push(place);
        }
        places
    }
    /// Modules of a bus stand in the order of its devices.
    fn before(strip: &Strip, gear: usize) -> usize {
        let before = strip.gear[..gear].iter();
        before
            .filter(|g| match &g.what {
                What::Module(..) => true,
                What::Plugin(p) => !p.instrument(),
                _ => false,
            })
            .count()
    }
    /// The parameter an automation target stands for.
    fn param(
        s: &Session,
        owner: Owner,
        strip: &Strip,
        places: &[usize],
        gear: usize,
        n: usize,
    ) -> Option<Param> {
        match &strip.gear.get(gear)?.what {
            What::Own(unit, _) => {
                let unit = match unit {
                    Unit::Insert(_) => Unit::Insert(*places.get(gear)?),
                    unit => *unit,
                };
                rack::params(s, owner, unit).get(n).cloned()
            }
            What::Plugin(p) => {
                let id = p.params().get(n)?.id;
                let module = match owner {
                    Owner::Bus(bus) => {
                        let p = &s.routing.bus(bus)?.effects;
                        Some(p.module(Self::before(strip, gear))?.id)
                    }
                    _ => u16::try_from(*places.get(gear)?).ok(),
                };
                Some(match module {
                    None => Param::Plugin {
                        plugin: p.id().into(),
                        id,
                    },
                    Some(module) => Param::Hosted { module, id },
                })
            }
            What::Module(m, map) => {
                let module = match owner {
                    Owner::Bus(id) => {
                        let p = &s.routing.bus(id)?.effects;
                        p.module(Self::before(strip, gear))?.id
                    }
                    _ => *places.get(gear)? as u16,
                };
                Some(Param::Module {
                    module,
                    kind: m.kind,
                    param: *map.get(n)? as u8,
                })
            }
            What::Unknown => None,
        }
    }
    fn curves(
        &mut self,
        s: &mut Session,
        owner: Owner,
        strip: &Strip,
        places: &[Place],
        gear: &[usize],
        clock: &Clock,
    ) -> Result<()> {
        let mut out: Vec<Curve> = vec![];
        let extra = strip.extra.as_ref();
        let (gain, pan) = extra.map_or((false, false), |x| x.on_fader);
        for line in &strip.lines {
            let param = match line.goal {
                Goal::Volume if gain => Some(Param::Gain),
                Goal::Pan if pan => Some(Param::Pan),
                Goal::Volume => Some(Param::Volume),
                Goal::Pan => Some(Param::Balance),
                Goal::Mute => Some(Param::Mute),
                Goal::Gain => Some(Param::Gain),
                Goal::Send(to) => match places.get(to) {
                    Some(Place::Bus(id)) => Some(Param::Send(*id)),
                    _ => None,
                },
                Goal::Gear(g, n) => Self::param(s, owner, strip, gear, g, n),
            };
            let Some(param) = param.filter(|p| automation::info(s, owner, p).is_some()) else {
                self.report.lost(format!(
                    "Automation on {:?} of something that is not here",
                    strip.name
                ));
                continue;
            };
            let mut points = line.points.clone();
            if gain && line.goal == Goal::Volume && strip.volume > 0. {
                points.iter_mut().for_each(|p| p.1 /= strip.volume);
            }
            let points = fold(&points, |b| clock.frame(b));
            if points.is_empty() || out.iter().any(|c| c.param == param) {
                continue;
            }
            let numbered = |id: u16| match owner {
                Owner::Track(i) => s.tracks[i].lane.chain.iter().any(|d| d.id == id),
                _ => false,
            };
            if !matches!(param, Param::Insert { device, .. } if numbered(device)) {
                automation::settle(s, owner, &param);
            }
            out.push(Curve {
                param,
                label: String::new(),
                points,
            });
        }
        if out.len() > automation::MAX_CURVES {
            out.truncate(automation::MAX_CURVES);
            self.report.lost(format!(
                "Automation curves of {:?} after the first {}",
                strip.name,
                automation::MAX_CURVES
            ));
        }
        for c in &mut out {
            c.label = automation::info(s, owner, &c.param).map_or_else(String::new, |i| i.label());
        }
        let track = match owner {
            Owner::Track(i) => i,
            Owner::Bus(id) => {
                if let Some(b) = s.routing.buses.iter_mut().find(|b| b.id == id) {
                    b.curves = out;
                }
                return Ok(());
            }
            Owner::Clip(..) | Owner::Slot(..) => return Ok(()),
        };
        // Curves of devices inside clips can be named now.
        let named = |c: &Curve| -> Option<Param> {
            match &c.param {
                Param::Plugin { plugin, id } if plugin.starts_with('\0') => {
                    let g = plugin[1..].parse().ok()?;
                    Self::param(s, owner, strip, gear, g, *id as usize)
                }
                p => Some(p.clone()),
            }
        };
        let lane = &s.tracks[track].lane;
        let all = lane
            .clips
            .iter()
            .chain(lane.slots.iter().flatten().flatten());
        let mut names: Vec<Vec<Option<Param>>> =
            all.map(|c| c.curves.iter().map(named).collect()).collect();
        names.reverse();
        let mut lost = false;
        let lane = &mut s.tracks[track].lane;
        let all = lane.clips.iter_mut();
        for c in all.chain(lane.slots.iter_mut().flatten().flatten()) {
            let mut names = names.pop().unwrap_or_default().into_iter();
            c.curves.retain_mut(|x| match names.next().flatten() {
                Some(p) => {
                    x.param = p;
                    true
                }
                None => {
                    lost = true;
                    false
                }
            });
            if !automation::valid_to(MAX_FRAMES * 2, &c.curves) {
                c.curves.clear();
                lost = true;
            }
        }
        if lost {
            self.report.lost(format!(
                "Automation inside clips of {:?} for something that is not here",
                strip.name
            ));
        }
        // The gain and pan envelopes have fields of their own while they fit.
        let lane = &mut s.tracks[track].lane;
        if let Some(x) = extra {
            let own = &x.lane;
            lane.curves.clear();
            for c in &mut out {
                if let Some(o) = own.curves.iter().find(|o| o.param == c.param) {
                    if same(&c.param, &c.points, &o.points) {
                        *c = o.clone();
                    }
                }
            }
            for (param, field, plain) in [
                (Param::Gain, &own.automation, 0),
                (Param::Pan, &own.pan_curve, 1),
            ] {
                let shape = if own.stepped {
                    Shape::Hold
                } else {
                    Shape::Linear
                };
                let norm = |v: f32| if plain == 0 { v / 2. } else { (v + 1.) / 2. };
                let as_points: Vec<Point> = field
                    .iter()
                    .map(|p| Point::new(p.0, norm(p.1), shape))
                    .collect();
                let at = out.iter().position(|c| c.param == param);
                if let Some(at) =
                    at.filter(|&i| !field.is_empty() && same(&param, &out[i].points, &as_points))
                {
                    out.remove(at);
                    let target = match plain {
                        0 => &mut lane.automation,
                        _ => &mut lane.pan_curve,
                    };
                    target.clone_from(field);
                }
            }
        }
        if let Some(x) = extra {
            let place = |p: &Param| x.lane.curves.iter().position(|c| c.param == *p);
            out.sort_by_key(|c| place(&c.param).unwrap_or(usize::MAX));
        }
        lane.curves = out;
        Ok(())
    }

    fn route(&mut self, s: &mut Session, song: &Song, places: &[Place]) {
        let known = |i: usize| match places.get(i) {
            Some(Place::Bus(id)) => Some(*id),
            _ => None,
        };
        // A group that did not get a bus passes its tracks on.
        let resolve = |mut out: Out| -> (Output, Option<u16>) {
            for _ in 0..song.strips.len() + 1 {
                match out {
                    Out::Master => return (Output::Master, None),
                    Out::Off => return (Output::Off, None),
                    Out::Strip(i) => match places.get(i) {
                        Some(Place::Bus(id)) => return (Output::Bus(*id), None),
                        Some(Place::Group(n)) => return (Output::Master, Some(*n)),
                        Some(Place::Gone) => out = song.strips[i].out,
                        _ => return (Output::Master, None),
                    },
                }
            }
            (Output::Master, None)
        };
        let mut levels = false;
        let main = song.exact.as_ref().map_or(0, |x| x.main);
        if s.routing.index(main).is_some() {
            s.routing.main = main;
        }
        for (i, strip) in song.strips.iter().enumerate() {
            let (mut output, group) = resolve(strip.out);
            let own = strip.extra.as_ref().map(|x| x.lane.routing.output);
            let bus = song.exact.as_ref().and_then(|x| x.buses.get(&strip.key));
            let own = own.or(bus.map(|b| b.output));
            if output == Output::Bus(s.routing.main) && s.routing.main != 0 {
                // On the way to the master, which others have to be told.
                if own == Some(Output::Master) {
                    output = Output::Master;
                }
            }
            if let (Output::Off, Some(port @ Output::Port(_))) = (output, own) {
                // The format has no words for outputs of a device.
                output = port;
            }
            let mut sends: Vec<routing::Send> = vec![];
            for &(to, level, pre) in &strip.sends {
                // Some programs give every channel a closed send to itself.
                if to == i && level == 0. {
                    continue;
                }
                levels |= level > 2.;
                if let Some(bus) = known(to).filter(|b| sends.iter().all(|s| s.bus != *b)) {
                    sends.push(routing::Send {
                        bus,
                        level: level.clamp(0., 2.) as f32,
                        pre,
                    });
                } else {
                    self.report.lost(format!(
                        "A send of {:?} to something that is no bus",
                        strip.name
                    ));
                }
            }
            if sends.len() > routing::MAX_SENDS {
                sends.truncate(routing::MAX_SENDS);
                self.report.lost(format!(
                    "Sends of {:?} beyond the first {}",
                    strip.name,
                    routing::MAX_SENDS
                ));
            }
            match &places[i] {
                Place::Bus(id) => {
                    let Some(b) = s.routing.index(*id) else {
                        continue;
                    };
                    let old = s.routing.buses[b].clone();
                    (s.routing.buses[b].output, s.routing.buses[b].sends) = (output, sends);
                    if routing::check(s).is_err() {
                        // Closed sends are often there for every pair of them.
                        s.routing.buses[b].sends.retain(|x| x.level > 0.);
                    }
                    if routing::check(s).is_err() {
                        s.routing.buses[b] = old;
                        self.report.lost(format!(
                            "The routing of {:?}, which fed back into itself",
                            strip.name
                        ));
                    }
                }
                Place::Tracks(made) => {
                    for &t in made {
                        let l = &mut s.tracks[t].lane;
                        (l.routing.output, l.routing.sends) = (output, sends.clone());
                        if let Some(n) = group {
                            (l.group, l.bus) = (n, true);
                        }
                    }
                }
                _ => {}
            }
        }
        if levels {
            self.report.rough("Sends reach +6 dB at most");
        }
    }
    /// Say which tracks have modulators. They name buses and tracks as
    /// TrackCraft did, which only its own notes on the project can tell apart.
    fn modulators(&mut self, s: &mut Session, exact: bool) {
        for t in s.tracks.iter_mut().filter(|_| !exact) {
            t.lane.rename_carried(|p| p.sends_to().is_none());
        }
        let tracks = s.tracks.iter_mut().map(|t| &mut t.lane);
        // Those in chains go with what stores the chains.
        let tracks = tracks.map(|l| (&l.name, &mut l.modulation));
        let buses = s.routing.buses.iter_mut();
        let buses = buses.map(|b| (&b.name, &mut b.modulation));
        for (name, all) in tracks.chain(buses) {
            if all.list.is_empty() {
                continue;
            }
            self.report.of(
                Fate::Kept,
                "Modulators, which only TrackCraft can store",
                name,
            );
            let lost = match exact {
                true => vec![],
                false => all.repoint(|_| None, |_| None),
            };
            if !lost.is_empty() {
                self.report.lost(format!(
                    "Modulation on {name:?}, whose other end is not known: {}",
                    lost.join(", ")
                ));
            }
        }
    }
    /// The folders as they are nested in the file, with the tracks in them.
    fn folders(&mut self, s: &mut Session, song: &Song, places: &[Place], exact: Option<&Exact>) {
        // Folders of the strips so far. One that was left out passes its
        // content on to the one around it.
        let mut ids: Vec<u16> = vec![];
        // How many folders are around what lies in each of them.
        let mut deep: HashMap<u16, usize> = HashMap::new();
        let known: HashSet<u16> = exact.iter().flat_map(|x| &x.folders).map(|f| f.1.id).collect();
        let mut next = 1;
        let mut before = 0;
        for (i, strip) in song.strips.iter().enumerate() {
            let parent = strip.inside.and_then(|k| ids.get(k)).copied().unwrap_or(0);
            ids.push(parent);
            if let Place::Tracks(made) = &places[i] {
                made.iter().for_each(|&t| s.tracks[t].lane.folder = parent);
                before += made.len();
            }
            if !matches!(strip.role, Role::Folder { .. }) {
                continue;
            }
            if s.folders.len() == MAX_FOLDERS {
                self.report
                    .lost(format!("Folders after the first {MAX_FOLDERS}"));
                continue;
            }
            let level = deep.get(&parent).copied().unwrap_or(0) + 1;
            if level > MAX_NESTED {
                self.report
                    .lost(format!("Folders with more than {MAX_NESTED} in each other"));
                continue;
            }
            let own = exact.and_then(|x| x.folder(&strip.key));
            let free = |id: &u16| *id != 0 && !deep.contains_key(id);
            let id = own.map(|f| f.id).filter(free);
            let id = id.or_else(|| (next..=u16::MAX).find(|id| free(id) && !known.contains(id)));
            let Some(id) = id else { continue };
            if !known.contains(&id) {
                next = id;
            }
            deep.insert(id, level);
            let mut f = Folder {
                id,
                name: strip.name.clone(),
                parent,
                bus: match places[i] {
                    Place::Bus(id) => id,
                    _ => 0,
                },
                look: Look {
                    color: strip.color.map_or(0, track_hue),
                    ..Look::default()
                },
                at: before,
                ..Folder::default()
            };
            if let Some(own) = own.filter(|o| o.look.valid()) {
                (f.folded, f.at) = (own.folded, own.at);
                f.stem = own.stem.clone().filter(|t| t.valid());
                if clean(&own.name) == f.name && own.name.chars().count() <= 80 {
                    f.name.clone_from(&own.name);
                }
                let color = match strip.color {
                    Some(rgb) if rgb != hue_rgb(own.look.color, 0) => f.look.color,
                    _ => own.look.color,
                };
                f.look = Look { color, ..own.look };
            }
            s.folders.push(f);
            ids[i] = id;
        }
        let own = exact.map_or(&[][..], |x| &x.folders);
        let mut ranks = HashMap::new();
        for (k, o) in own.iter().enumerate() {
            ranks.entry(o.1.id).or_insert(k);
        }
        s.folders.sort_by_key(|f| ranks.get(&f.id).copied().unwrap_or(usize::MAX));
    }
    /// Put tracks and buses back in TrackCraft's order.
    fn arrange(&mut self, s: &mut Session, song: &Song, places: &[Place], x: &Exact) {
        let rank = |key: &str| x.order.iter().position(|k| k == key).unwrap_or(usize::MAX);
        let mut ranks = vec![usize::MAX; s.tracks.len()];
        for (strip, place) in song.strips.iter().zip(places) {
            match place {
                Place::Tracks(made) => made.iter().for_each(|&t| ranks[t] = rank(&strip.key)),
                Place::Bus(id) => {
                    let own = x.buses.get(&strip.key);
                    let b = s.routing.buses.iter_mut().find(|b| b.id == *id);
                    if let (Some(own), Some(b)) = (own, b) {
                        b.stem = own.stem.clone().filter(|t| t.valid());
                        if launcher::sweeps::valid(&own.sweeps) {
                            b.sweeps.clone_from(&own.sweeps);
                        }
                        if (b.pan - own.pan).abs() < 1e-6 {
                            b.pan = own.pan;
                        }
                        for c in &mut b.curves {
                            let o = own.curves.iter().find(|o| o.param == c.param);
                            if let Some(o) = o.filter(|o| same(&c.param, &c.points, &o.points)) {
                                *c = o.clone();
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut order: Vec<usize> = (0..ranks.len()).collect();
        order.sort_by_key(|&t| ranks[t]);
        // Another program may have moved tracks between folders. Then its order
        // counts, as the tracks of a folder have to follow each other.
        let tree = Tree::new(s);
        let mut spans = vec![(usize::MAX, 0, 0); s.folders.len()];
        for (at, t) in order.iter().enumerate() {
            for k in tree.outwards(tree.of(*t)) {
                let (a, b, count) = spans[k];
                spans[k] = (at.min(a), at.max(b), count + 1);
            }
        }
        if spans.iter().any(|(a, b, count)| *count > 0 && b + 1 - a != *count) {
            order.sort_unstable();
        }
        let mut tracks: Vec<Option<Track>> = s.tracks.drain(..).map(Some).collect();
        s.tracks = order.iter().filter_map(|&t| tracks[t].take()).collect();
        let keys: HashMap<u16, usize> = song
            .strips
            .iter()
            .zip(places)
            .filter_map(|(strip, p)| match p {
                Place::Bus(id) => Some((*id, rank(&strip.key))),
                _ => None,
            })
            .collect();
        s.routing
            .buses
            .sort_by_key(|b| keys.get(&b.id).copied().unwrap_or(usize::MAX));
        s.routing.retired = x.retired;
    }
}
/// Where a strip went.
enum Place {
    Tracks(Vec<usize>),
    Bus(u16),
    /// One of the older numbered groups.
    Group(u16),
    Gone,
}
/// The tempo that most of these clips play at. Their notes keep its grid.
fn usual(s: &Session, jobs: &[Job], clock: &Clock) -> Bpm {
    let mut time: BTreeMap<Bpm, u64> = BTreeMap::new();
    for j in jobs.iter().filter(|j| j.slot.is_none()) {
        let from = frame_of(clock, j.piece.at);
        let to = frame_of(clock, j.piece.at + j.piece.len);
        for x in s.sections() {
            let shared = to.min(x.end).saturating_sub(from.max(x.frame));
            *time.entry(x.bpm).or_default() += shared;
        }
    }
    let most = time.into_iter().max_by_key(|t| t.1);
    most.filter(|t| t.1 > 0).map_or(s.bpm, |t| t.0)
}
/// What to say about a plug-in that was not approved on this computer.
pub fn waits(name: &str) -> String {
    format!(
        "Plug-in {name:?} is kept with its settings, and bypassed until you choose it on the \
         Inserts page"
    )
}
fn has_instrument(strip: &Strip) -> bool {
    strip.gear.iter().any(|g| match &g.what {
        What::Own(u, _) => *u == Unit::Instrument,
        What::Plugin(p) => p.instrument(),
        _ => false,
    })
}
/// Give a note the points that a file has for its lanes. The older settings of
/// notes are used where they say the same, and curves for everything else.
pub fn express(
    e: &mut sequence::Expression,
    mut lines: Vec<(expression::Lane, Vec<expression::Point>)>,
) {
    use expression::Lane::*;
    // What the older end level means depends on whether pressure has a curve.
    lines.sort_by_key(|l| (l.0 == Gain, l.0));
    for (lane, points) in lines {
        let (Some(a), Some(b)) = (points.first(), points.last()) else {
            continue;
        };
        let (a, b) = (a.1, b.1);
        let mut plain = *e;
        match lane {
            Pitch => (plain.cents, plain.slide) = (a.clamp(-200, 200), (b - a).clamp(-1200, 1200)),
            Pressure => plain.touch = (b / 10) as i8,
            Timbre => plain.timbre = (a / 10) as i8,
            Gain => plain.pressure = ((b - 1000) / 10).clamp(-100, 100) as i8,
            Pan => plain.pan = (a / 10) as i8,
        }
        if follows_line(&plain, lane, &points, 0.) {
            *e = plain;
        } else {
            e.curves = e.curves.with(lane, points);
        }
    }
}
/// Whether a note does what these points say, up to a distance.
pub fn follows_line(
    e: &sequence::Expression,
    lane: expression::Lane,
    points: &[expression::Point],
    close: f32,
) -> bool {
    let near = |t: u16, v: f32| (e.at(lane, f64::from(t) / f64::from(LIFE)) - v).abs() <= close;
    let ends = [0, LIFE].map(|t| (t, expression::read(points, t)));
    let all = points.iter().map(|p| (p.0, f32::from(p.1)));
    all.chain(ends).all(|(t, v)| near(t, v))
}
/// Two notes that sound alike, whatever says so.
fn alike(a: &sequence::Expression, b: &sequence::Expression) -> bool {
    let mut lanes = expression::Lane::ALL.iter();
    lanes.all(|&l| a.points(l) == b.points(l))
}
pub fn clean(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    match name.trim() {
        "" => "Track".into(),
        n => n.into(),
    }
}
fn frame_of(clock: &Clock, beat: f64) -> u64 {
    clock.frame(beat).round().clamp(0., MAX_FRAMES as f64) as u64
}
/// Frames between two rounded places, so that neighbours meet.
fn span(clock: &Clock, at: f64, len: f64) -> u64 {
    (frame_of(clock, at + len) - frame_of(clock, at).min(frame_of(clock, at + len))).max(1)
}
/// Name, colour, loop and fades. `media` gives the media frame of a moment.
fn dress(c: &mut Clip, job: &Job, media: impl Fn(f64) -> f64, clock: &Clock, whole: u64) {
    let p = &job.piece;
    c.len = c.len.min(MAX_FRAMES - c.start.min(MAX_FRAMES - 1));
    let (offset, len) = (c.offset, c.len);
    c.set_cue(|cue| {
        cue.name = p
            .name
            .chars()
            .filter(|c| !c.is_control())
            .take(80)
            .collect();
        cue.color = p.color;
        if job.slot.is_none() {
            return;
        }
        let place = |t: f64| (media(t).round() as u64).clamp(offset, offset + len) - offset;
        cue.entry = place(p.from).min(len - 1);
        cue.looped = p.cycle.is_some();
        if let Some((a, b)) = p.cycle {
            let (a, b) = (place(a).min(len - 1), place(b));
            cue.loop_start = a;
            cue.loop_len = if b >= len {
                0
            } else {
                b.saturating_sub(a).max(1)
            };
        }
    });
    let frames = |beats: f64, end: bool| {
        let at = p.at + if end { p.len - beats } else { 0. };
        ((clock.frame(at + beats) - clock.frame(at)).round().max(0.) as u64).min(len)
    };
    let (up, down) = (frames(p.fades.0, false), frames(p.fades.1, true));
    c.fade_in = (up > 0).then_some((offset, offset + up));
    let end = (offset + len).min(whole);
    c.fade_out = (down > 0).then_some((end - down, end));
}
/// Take over what TrackCraft kept about a clip, if it is still the same clip.
fn adopt(c: &mut Clip, x: &Clip, whole: u64, slot: bool) -> bool {
    // A clip in the launcher may still know where it was in the arrangement.
    let place = if slot { x.start } else { c.start };
    if place != x.start
        || place > MAX_FRAMES - c.len
        || c.len.abs_diff(x.len) > 1
        || c.silent != (x.silent || x.off)
    {
        return false;
    }
    c.start = place;
    c.agree(x);
    (c.silent, c.off) = (x.silent, x.off);
    c.comment = note(&c.comment, Some(&x.comment));
    let moved = c.offset != x.offset;
    let shift = |v: u64| (v + c.offset).saturating_sub(x.offset).min(whole);
    let pair = |f: Option<(u64, u64)>| f.map(|(a, b)| (shift(a), shift(b))).filter(|(a, b)| a < b);
    let about = |a: Option<(u64, u64)>, b: Option<(u64, u64)>| {
        // Fades that were cut by the clip's edge are only as long as they show.
        let len = |f: Option<(u64, u64)>| f.map_or(0, |f| f.1 - f.0);
        let seen = b.map(|(a, b)| (a.max(c.offset), b.min(c.offset + c.len)));
        len(a).abs_diff(len(seen.filter(|(a, b)| a < b))) <= 1
    };
    let mut level = x.level.clone();
    level.envelope = level.envelope.iter().map(|p| (shift(p.0), p.1)).collect();
    let near = |a: f32, b: f32| (a - b).abs() <= 1e-5 * b.abs().max(1.);
    let (fade_in, fade_out) = (pair(x.fade_in), pair(x.fade_out));
    if about(c.fade_in, fade_in) {
        c.fade_in = fade_in;
        c.level.shape.0 = level.shape.0;
    }
    if about(c.fade_out, fade_out) {
        c.fade_out = fade_out;
        c.level.shape.1 = level.shape.1;
    }
    let points = c.level.envelope.iter().zip(&level.envelope);
    if c.level.envelope.len() == level.envelope.len()
        && c.level.gain == 1.
        && points.clone().count() > 0
        && points
            .clone()
            .all(|(a, b)| near(a.1, b.1 * level.gain) && a.0.abs_diff(b.0) <= 1)
    {
        // The file has gain and envelope in one.
        c.level.gain = level.gain;
        c.level.envelope = level.envelope;
    } else if near(c.level.gain, level.gain) {
        c.level.gain = level.gain;
    }
    if near(c.level.pan, level.pan) {
        c.level.pan = level.pan;
    }
    (c.straight, c.past) = (x.straight, x.past);
    c.brace = pair(x.brace);
    c.tail = x.tail.map(shift);
    c.takes = takes::shifted(x, c.offset, whole);
    if !moved {
        (c.blend, c.turn) = (x.blend.clone(), x.turn);
    }
    let kept: Vec<Curve> = x
        .curves
        .iter()
        .filter(|o| {
            let mut own = (*o).clone();
            own.points.iter_mut().for_each(|p| p.at = shift(p.at));
            let read = c
                .curves
                .iter()
                .find(|r| r.points.len() == straight(&own.points).len());
            read.is_some_and(|r| same(&own.param, &r.points, &own.points))
        })
        .cloned()
        .collect();
    if kept.len() == x.curves.len() && kept.len() == c.curves.len() {
        for (c, o) in c.curves.iter_mut().zip(kept) {
            c.points = o.points;
            c.points.iter_mut().for_each(|p| p.at = shift(p.at));
            c.label = o.label;
        }
    }
    let mut cue = x.cue().clone();
    let now = c.cue().clone();
    if (cue.name.as_str(), cue.color) == (now.name.as_str(), now.color) {
        let len = c.len;
        cue.loop_start = cue.loop_start.min(len);
        c.launch = (cue != Cue::default()).then(|| Box::new(cue));
    }
    true
}

/// Notes of one clip in ticks of a sequence, and how content time maps there.
#[derive(Clone)]
struct Set {
    notes: Vec<Note>,
    /// Ticks that have to be there.
    end: u32,
    /// The part the clip plays.
    window: (u32, u32),
    /// Project beat of the content's beginning, and its frame.
    origin: (f64, f64),
    /// Frames put in front so that nothing lies before the start.
    pad: f64,
}
impl Set {
    fn local(&self, c: f64, clock: &Clock) -> f64 {
        clock.frame(self.origin.0 + c) - self.origin.1
    }
    fn trim(&mut self) {
        let (from, to) = self.window;
        self.notes
            .retain(|n| n.tick < to && n.tick.saturating_add(n.len) > from);
        for n in &mut self.notes {
            let len = n.len.min(to - n.tick);
            n.expression = n
                .expression
                .part(0., f64::from(len) / f64::from(n.len.max(1)));
            n.len = len;
        }
        self.end = to;
    }
}
struct Music {
    /// First bar of each set of notes.
    sets: Vec<(u32, Set)>,
    clips: Vec<(Job, u32, Set)>,
    bars: u32,
    count: usize,
}
type Fitted = (Music, Vec<Job>);
fn score(job: &Job, clock: &Clock, bpm: Bpm, swing: u8) -> Set {
    let p = &job.piece;
    let at = if job.slot.is_some() { 0. } else { p.at };
    let beat = at - p.from;
    let origin = (beat, clock.frame(beat));
    let local = |c: f64| clock.frame(beat + c) - origin.1;
    let tones: &[Tone] = match &p.body {
        Body::Notes(n) => n,
        _ => &[],
    };
    let (lo, hi) = job.window();
    let first = tones.iter().map(|t| t.at).fold(lo, f64::min);
    let seq = Sequence::new(bpm, 1);
    let bar = FRAMES * 240. / bpm.f64();
    // Places in frames are rounded, so less than half a tick is none.
    let pads = (-local(first) / bar - 0.5 / BAR as f64).ceil().max(0.);
    let pad = pads * bar;
    let tick = |c: f64| {
        let frame = (local(c) + pad).round().max(0.) as u64;
        seq.tick_at(frame, swing).round().max(0.) as u32
    };
    let mut notes: Vec<Note> = tones
        .iter()
        .take(MAX_NOTES * 4)
        .map(|t| {
            let on = tick(t.at);
            Note {
                tick: on,
                key: t.key,
                len: tick(t.at + t.len).saturating_sub(on).max(1),
                velocity: t.velocity.clamp(1, 127),
                expression: t.expression,
                ops: t.ops,
            }
        })
        .collect();
    notes.sort_unstable();
    notes.dedup_by(|b, a| (a.tick, a.key) == (b.tick, b.key));
    let window = (tick(lo), tick(hi).max(tick(lo) + 1));
    let last = notes.iter().map(|n| n.tick.saturating_add(n.len)).max();
    Set {
        end: window.1.max(last.unwrap_or(0)),
        notes,
        window,
        origin,
        pad,
    }
}
impl Session {
    /// Whole bars that hold everything that rings after a note, up to eight.
    fn ring_bars(&self, player: &Player) -> Result<u32> {
        let bar = Sequence::new(player.seq.bpm, 1).frames();
        let ring = match player.seq.patch {
            // Samples decide it for some, and they are not read yet.
            Some(_) => RATE as u64 * 6,
            None => player.seq.ring(player.voice, &vec![])?.0,
        };
        Ok(ring.div_ceil(bar).clamp(1, 8) as u32)
    }
}
fn session_synth(player: &Player, bpm: Bpm) -> Result<Track> {
    super::super::synth(bpm, player.pattern.clone(), player.voice, player.swing)
}

/// How content time runs in frames of the timeline.
struct Time {
    /// The project beat of content zero, or None if content runs in seconds.
    beat: Option<f64>,
}
impl Time {
    fn at(&self, c: f64, clock: &Clock) -> f64 {
        match self.beat {
            Some(b) => clock.frame(b + c) - clock.frame(b),
            None => c * FRAMES,
        }
    }
}
struct Lay {
    clip: Clip,
    chart: Option<Chart>,
    time: Time,
    /// Time of the clip's first frame.
    zero: f64,
}
/// Where a clip of audio lies in its file. None if it has none of it.
fn lie(job: &Job, a: &Sound, clock: &Clock, base: u64, frames: u64) -> Option<Lay> {
    let p = &job.piece;
    let slot = job.slot.is_some();
    let at = if slot { 0. } else { p.at };
    let time = Time {
        beat: a.beats.then_some(at - p.from),
    };
    let start = frame_of(clock, at);
    let (mut lo, mut hi) = job.window();
    if !a.beats && !slot {
        // The length on the timeline is what counts.
        hi = lo + span(clock, p.at, p.len) as f64 / FRAMES;
    }
    let seconds = frames as f64 / FRAMES;
    if a.warp.len() < 2 {
        // Played as it is. Content time in beats runs at the tempo there.
        let source = |c: f64| time.at(c, clock) / FRAMES;
        let (from, to) = (source(lo), source(hi).min(seconds));
        let late = (-from).max(0.);
        let offset = ((from + late) * FRAMES).round() as u64;
        let len = ((to - from - late) * FRAMES).round();
        if len < 1. || offset >= frames {
            return None;
        }
        let zero = time.at(lo, clock) + late * FRAMES;
        let clip = Clip {
            start: start + (late * FRAMES).round() as u64,
            offset: base + offset,
            len: (len as u64).min(frames - offset),
            ..Clip::default()
        };
        // A transposition alone still needs the stretcher.
        let chart = (a.cents != 0. || !a.bend.is_empty()).then(|| Chart {
            anchors: vec![(clip.offset, 0), (clip.offset + clip.len, clip.len)],
            beats: vec![],
            ..pitch(a, |c| base as f64 + source(c) * FRAMES)
        });
        return Some(Lay {
            clip,
            chart,
            time,
            zero,
        });
    }
    // Rising in both times, or it could not be played.
    let mut warp: Vec<(f64, f64)> = vec![];
    for &w in &a.warp {
        if warp
            .last()
            .is_none_or(|l| w.0 > l.0 + 1e-9 && w.1 > l.1 + 1e-9)
        {
            warp.push(w);
        }
    }
    if warp.len() < 2 {
        return None;
    }
    let line = |points: &[(f64, f64)], x: f64| {
        let i = points
            .partition_point(|p| p.0 <= x)
            .clamp(1, points.len() - 1);
        let (a, b) = (points[i - 1], points[i]);
        a.1 + (x - a.0) * (b.1 - a.1) / (b.0 - a.0)
    };
    let back: Vec<(f64, f64)> = warp.iter().map(|w| (w.1, w.0)).collect();
    // Only as much as the file holds.
    lo = lo.max(line(&back, 0.));
    hi = hi.min(line(&back, seconds));
    if hi - lo < 1e-6 {
        return None;
    }
    let zero = time.at(lo, clock);
    let first = time.at(p.from.min(job.window().0), clock);
    let begin = start + (zero - first).round().max(0.) as u64;
    let t = |c: f64| (time.at(c, clock) - zero).round().max(0.) as u64;
    let source = |c: f64| {
        let frame = (line(&warp, c) * FRAMES).round().clamp(0., frames as f64);
        base + frame as u64
    };
    let mut moments = vec![lo, hi];
    moments.extend(warp.iter().map(|w| w.0));
    if let Some(b) = time.beat {
        moments.extend(clock.bends().map(|x| x - b));
    }
    moments.retain(|c| (lo..=hi).contains(c));
    moments.sort_by(f64::total_cmp);
    let mut anchors: Vec<(u64, u64)> = vec![];
    let mut beats: Vec<(u64, f64)> = vec![];
    let end = (source(hi), t(hi));
    for c in moments {
        let new = (source(c), t(c));
        let gap = elastic::GAP;
        let clear = |a: (u64, u64), b: (u64, u64)| a.0 + gap <= b.0 && a.1 + gap <= b.1;
        let edge = c == hi;
        if anchors.is_empty()
            || edge
            || anchors.last().is_some_and(|l| clear(*l, new)) && clear(new, end)
        {
            if edge && anchors.last().is_some_and(|l| *l == new) {
                continue;
            }
            anchors.push(new);
            beats.push((new.1, c - lo));
        }
    }
    if !slot {
        // End where the timeline does, whatever was rounded on the way.
        let whole = lo == job.window().0 && hi == job.window().1;
        if let Some(last) = anchors.last_mut().filter(|_| whole) {
            last.1 = span(clock, p.at, p.len);
            beats.last_mut()?.0 = last.1;
        }
    }
    let (a0, a1) = (*anchors.first()?, *anchors.last()?);
    if anchors.len() < 2 || a1.0 <= a0.0 || a1.1 == 0 {
        return None;
    }
    let mut chart = Chart {
        anchors,
        beats: if a.beats { beats } else { vec![] },
        ..pitch(a, |c| source(c) as f64)
    };
    let plain = chart.cents == 0
        && chart.bend.is_empty()
        && chart
            .anchors
            .iter()
            .all(|x| (x.0 - a0.0).abs_diff(x.1) <= 2);
    if plain {
        // The original speed. Exact places keep the original samples.
        let len = a1.1.min(base + frames - a0.0);
        chart.anchors = vec![(a0.0, 0), (a0.0 + len, len)];
        let total = chart.beats.last().map(|b| b.1);
        chart.beats = total.map_or(vec![], |b| vec![(0, 0.), (len, b)]);
    }
    Some(Lay {
        clip: Clip {
            start: begin,
            offset: a0.0,
            len: chart.anchors[chart.anchors.len() - 1].0 - a0.0,
            ..Clip::default()
        },
        chart: Some(chart),
        time,
        zero,
    })
}
/// The pitch and sound of a clip, without its markers.
fn pitch(a: &Sound, source: impl Fn(f64) -> f64) -> Chart {
    let most = elastic::MAX_CENTS;
    let mut bend: Vec<(u64, i32)> = vec![];
    for (c, cents) in &a.bend {
        let at = source(*c).round().max(0.) as u64;
        if bend.last().is_none_or(|b| b.0 < at) && bend.len() < elastic::MAX_BENDS {
            bend.push((at, (cents.round() as i32).clamp(-most, most)));
        }
    }
    let mut style = a.style.unwrap_or_else(Style::fresh);
    if !bend.is_empty() && !style.mode.bends() {
        style.mode = Mode::Stretch;
    }
    Chart {
        anchors: vec![],
        beats: vec![],
        cents: (a.cents.round() as i32).clamp(-most, most),
        bend,
        style,
    }
}
/// The edits that make an event of a chart: its pitch curve is one that can be
/// drawn.
fn apart(chart: &Chart) -> Vec<Edit> {
    let mut chart = chart.clone();
    let bend = std::mem::take(&mut chart.bend);
    let points = bend.iter().map(|&(at, cents)| {
        let v = 0.5 + f64::from(cents) / (2. * super::super::stretch::GLIDE);
        Point::new(at, v as f32, Shape::Linear)
    });
    let line: Vec<Point> = points.collect();
    let mut out = vec![Edit::Chart(Box::new(chart))];
    if !line.is_empty() {
        out.push(Edit::Glide(line));
    }
    out
}
/// Whether a warp that TrackCraft kept is the one in the file.
fn follows(w: &elastic::Warp, clip: Option<&Clip>, chart: &Chart) -> bool {
    let Some(own) = clip.and_then(|c| elastic::Warp::of(c).ok()) else {
        return false;
    };
    let near = |a: &(u64, u64), b: &(u64, u64)| a.0.abs_diff(b.0) <= 2 && a.1.abs_diff(b.1) <= 2;
    let plain = chart.anchors.len() == 2 && own.anchors().len() == 2;
    let all = own
        .anchors()
        .iter()
        .all(|a| chart.anchors.iter().any(|b| near(a, b)));
    (plain || all)
        && near(&own.anchors()[0], &chart.anchors[0])
        && near(
            &own.anchors()[own.anchors().len() - 1],
            &chart.anchors[chart.anchors.len() - 1],
        )
        && w.cents() == chart.cents
        && !w.reversed()
}

/// The rules that a project file has to follow when it is opened.
pub fn check(s: &Session) -> Result<()> {
    ensure!(
        s.bpm.valid()
            && (1..=32).contains(&s.meter)
            && s.tempo.valid(s.bpm)
            && timing::valid(&s.markers)
            && s.play.valid()
            && s.launcher.valid()
            && s.routing.valid()
            && control::valid(&s.mappings)
            && s.globals.valid()
            && (0. ..=1.5).contains(&s.master)
            && s.tracks.len() <= MAX_TRACKS,
        "The project has settings that TrackCraft cannot keep"
    );
    for t in &s.tracks {
        let l = &t.lane;
        let clips = l.clips.iter().chain(l.slots.iter().flatten().flatten());
        ensure!(
            !l.clips.is_empty()
                && l.valid_studio_settings()
                && l.routing.valid()
                && l.midi.valid()
                && l.modular.valid()
                && l.sound.valid()
                && l.modulation.valid()
                && (0. ..=2.).contains(&l.volume)
                && (-1. ..=1.).contains(&l.pan)
                && (0. ..=1.).contains(&l.send)
                && automation::valid(&l.curves)
                && edits::valid_notes(&l.notes),
            "Track {:?} has settings that TrackCraft cannot keep",
            l.name
        );
        for c in clips {
            let whole = t.room(c);
            let media = t.media_of(c);
            ensure!(
                c.len > 0
                    && c.offset <= whole
                    && c.len <= whole - c.offset
                    && c.start <= MAX_FRAMES - c.len
                    && c.level.valid()
                    && automation::valid_to(whole.max(MAX_FRAMES), &c.curves)
                    && c.valid_reel(media.frames)
                    && c.valid_launch()
                    && c.brace.is_none_or(|(a, b)| a < b)
                    && c.elastic
                        .as_ref()
                        .is_none_or(|w| w.valid(c, media.frames))
                    && [c.fade_in, c.fade_out]
                        .into_iter()
                        .flatten()
                        .all(|(a, b)| a < b && b <= whole.max(media.frames))
                    && c.valid_view(l.sequence.as_ref(), l.swing),
                "A clip on {:?} cannot be placed",
                l.name
            );
        }
    }
    s.check_whole()
}
