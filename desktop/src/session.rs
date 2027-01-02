// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop format stores a versioned edit list followed by the actual WAV
//! files. Media is embedded. External inserts require a locally approved binary.
use crate::audio::exact::Exact;
use anyhow::{bail, ensure, Context, Result};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::{NamedTempFile, TempPath};

pub mod alike;
pub mod analysis;
pub mod autoclips;
pub mod bank;
pub mod bounce;
pub mod catalog;
pub mod carried;
mod cast;
pub mod clips;
pub mod control;
pub mod decode;
pub mod dice;
pub mod edits;
pub mod elastic;
pub mod events;
pub mod expression;
pub mod flow;
pub mod folders;
pub mod follow;
pub mod globals;
mod head;
pub mod hosted;
pub mod interchange;
pub mod join;
#[cfg(test)]
mod form_tests;
pub mod key;
#[cfg(test)]
mod key_tests;
pub mod lanes;
pub mod launcher;
pub mod layers;
pub mod level;
pub mod library;
pub mod exchange;
pub mod heard;
pub mod listening;
mod media;
mod midi;
pub mod mixed;
pub mod mpe;
pub mod notefx;
pub mod older;
pub mod onsets;
pub mod piece;
pub mod pitches;
pub mod preset;
pub mod range;
#[cfg(test)]
pub(crate) mod read_tests;
pub mod ranges;
pub mod rest;
pub mod rig;
pub mod saving;
pub mod snapshots;
pub(crate) mod sequence;
pub mod stems;
mod still;
pub mod stemtypes;
pub mod spread;
pub mod rate;
#[cfg(test)]
mod rate_tests;
pub mod stretch;
pub mod takes;
pub mod tempo;
#[cfg(test)]
mod tempo_tests;
mod timing;
pub mod transfer;
#[cfg(test)]
mod warp_tests;
pub(crate) mod wave;
#[cfg(test)]
pub use edits::pattern;
pub use media::{Frames, Reader};
pub use rate::{Grid, Kept, Rate};
pub use tempo::{Bpm, Section};
pub use timing::Marker;
mod studio;
pub use midi::{
    midi_messages, read_sequence, write_sequence_as, write_sequence_in, Beat, LiveMidi, MidiInput,
    Recorder, CHANNELS,
};
#[allow(unused_imports)] // Only Classic has a grid of steps.
pub use midi::{read_midi, write_midi};
#[cfg(test)]
pub use midi::Parser as Parsed;
pub use sequence::{
    sequence_track, Instrument, Live, Note, Sample, Sequence, BAR, MAX_BARS, MAX_NOTES,
    MAX_TAPE_NOTES, PPQ, STEP,
};
pub use studio::{synth, Device, Voice};

/// Frames in a second of the timeline and of everything that is worked out for
/// it, whatever the audio device and files run at. All other constants for it are
/// defined by this one, which `rate_tests` looks after.
pub const RATE: u32 = 48000;
pub const PEAK: usize = 1024;
pub const MAX_TRACKS: usize = 4096;
/// Numbered mix groups, one for each track that there can be. Builds that knew
/// 256 of them read the number of a group as one byte and refuse a higher one,
/// just as they refuse levels for more groups than that.
pub const MAX_GROUPS: usize = 4096;
/// Longest arrangement: a whole day.
pub const MAX_FRAMES: u64 = RATE as u64 * 3600 * 24;
/// Longest audio one track can hold, which is as long as an arrangement. Past
/// three hours and six minutes the files have another form, see `wave`. Builds
/// that knew three hours refuse a longer one by its size in the header.
pub const MAX_MEDIA: u64 = MAX_FRAMES;
const MAGIC: &[u8; 8] = b"TCSTUD01";
/// A project whose clips have notes of their own. Earlier versions cannot read
/// that, and say so when they see this. Later forms count on.
const PHRASED: &[u8; 8] = b"TCSTUD02";
/// A project with clips of audio that hold several events. It may have phrases
/// as well.
const EVENTED: &[u8; 8] = b"TCSTUD03";
/// Four builds that never met wrote this mark, each for something else: ways to
/// stretch and a mode for new clips; operators on events and curves that notes
/// and events carry; curves that are laid over others and clips of automation;
/// and curves in lanes that this version does not know. It is never written any
/// more, and only read where every word of it is known.
const PARTED: &[u8; 8] = b"TCSTUD04";
/// A project that stretches audio in a way added after the third form, or has a
/// mode of its own for new clips, whose events have operators, whose notes or
/// events carry curves, or that has curves laid over others or clips of
/// automation. It may have all of the above as well. An earlier version would
/// leave these out without a word, so it has to be told.
const ACTING: &[u8; 8] = b"TCSTUD05";
/// Every form that this version reads.
const FORMS: [&[u8; 8]; 5] = [MAGIC, PHRASED, EVENTED, PARTED, ACTING];
const NEWER: &str = "This project was saved by a newer version of TrackCraft";
// Scales with the track limit. Projects from 64-track builds stay below 8 MiB.

pub fn spec() -> WavSpec {
    WavSpec {
        channels: 2,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    }
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elastic: Option<elastic::Warp>,
    pub start: u64,
    pub offset: u64,
    pub len: u64,
    // Absolute source-frame anchors survive trims, moves and splits.
    #[serde(default)]
    pub fade_in: Option<(u64, u64)>,
    #[serde(default)]
    pub fade_out: Option<(u64, u64)>,
    #[serde(default)]
    pub silent: bool,
    /// Leave the project's groove out of this clip.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub straight: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<Box<launcher::Cue>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blend: Vec<launcher::Edge>,
    /// Which play of its notes this is, where the arrangement cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<notefx::Turn>,
    /// Automation that goes wherever the clip goes. Its times are source
    /// frames, as those of the fades.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<crate::audio::automation::Curve>,
    #[serde(default, skip_serializing_if = "level::Level::is_default")]
    pub level: level::Level,
    /// Marked region in media frames, for looping and range edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brace: Option<(u64, u64)>,
    /// Takes of this clip, and the comp of them that it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes: Option<Box<takes::Takes>>,
    /// How its notes run along a tempo that changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<flow::Flow>,
    /// Deactivated: it neither plays nor launches.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub off: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// The phrase it plays, on a track whose notes are kept in phrases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Box<clips::View>>,
    /// Events of its own, for a clip of audio. Without them it plays one stretch
    /// of its track's audio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reel: Option<Box<events::Reel>>,
    /// A clip of audio on a track that has notes as well. It plays the tape of
    /// its track. Clips of tracks with one kind do not say what they hold.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub audio: bool,
    /// Its sound has been through the devices of its track already, so it comes
    /// in behind them.
    #[serde(default, skip_serializing_if = "sequence::is_false")]
    pub past: bool,
    /// The frame of its source behind which it is the tail of a bounce that
    /// went on past the end of the song. See `bounce/length.rs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<u64>,
    /// What it has as one of the events of a clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<Box<events::Tag>>,
    /// How the engine counts the frames of its source. Those of a project are
    /// the ones of files. See `session/cast.rs`.
    #[serde(skip)]
    pub grid: Grid,
    /// Its start, offset and length in the project, where the engine counts in
    /// other frames. Whether two clips meet or play the same is asked of these.
    #[serde(skip)]
    pub told: Option<(u64, u64, u64)>,
    /// Frames that its fades and envelope are ahead of its source, for one of
    /// the stretches that a clip was laid out in. Never kept.
    #[serde(skip)]
    pub along: u64,
    /// The clip that a stretch laid out from an event is part of. Never kept.
    #[serde(skip)]
    pub over: Option<events::Over>,
}
impl Clip {
    pub fn end(&self) -> u64 {
        self.start + self.len
    }
    /// Start, offset and length as the project has them.
    pub fn placed(&self) -> (u64, u64, u64) {
        self.told.unwrap_or((self.start, self.offset, self.len))
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Debug)]
pub enum Fx {
    Dry,
    Filter,
    Drive,
    Delay,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    #[serde(default)]
    pub modular: crate::audio::modular::Patch,
    #[serde(
        default,
        skip_serializing_if = "crate::audio::routing::Channel::is_default"
    )]
    pub routing: crate::audio::routing::Channel,
    #[serde(default)]
    pub sound: crate::audio::sound::Patch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<crate::audio::plugins::Plugin>,
    #[serde(default)]
    pub bypass: bool,
    /// Plug-ins that change its notes, ahead of the instrument.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub players: Vec<hosted::Player>,
    /// It carries an output of another track's instrument.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feed: Option<hosted::Feed>,
    #[serde(default)]
    pub group: u16,
    #[serde(default)]
    pub pan_curve: Vec<(u64, f32)>,
    #[serde(default)]
    pub stepped: bool,
    #[serde(default)]
    pub follow: u8,
    #[serde(default)]
    pub has_appended_audio: bool,
    #[serde(default)]
    pub slots: Option<Vec<Option<Clip>>>,
    #[serde(default)]
    pub chain: Vec<Device>,
    #[serde(default)]
    pub depth: f32,
    #[serde(default)]
    pub pan_depth: f32,
    #[serde(default = "unity")]
    pub period: f32,
    #[serde(default)]
    pub voice: Voice,
    #[serde(default)]
    pub swing: u8,
    pub name: String,
    pub clips: Vec<Clip>,
    pub volume: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    pub fx: Fx,
    pub cutoff: f64,
    #[serde(default)]
    pub notes: Vec<(u8, u8, u8)>,
    // Multi-bar notes. Omitted when unused so classic projects stay readable
    // by earlier versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<Sequence>,
    #[serde(default)]
    pub effect_print: Option<(String, String, String)>,
    #[serde(default)]
    pub send: f64,
    #[serde(default)]
    pub comp_group: u8,
    #[serde(default)]
    pub bus: bool,
    #[serde(default)]
    pub duck: bool,
    #[serde(default)]
    pub automation: Vec<(u64, f32)>,
    /// Curves for everything else. The two envelopes above move here once
    /// they are bent. Left out when empty, as before this field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<crate::audio::automation::Curve>,
    /// Where its notes come from and go to.
    #[serde(default, skip_serializing_if = "control::Midi::is_default")]
    pub midi: control::Midi,
    /// The folder this track lies in, or zero.
    #[serde(default, skip_serializing_if = "folders::no_folder")]
    pub folder: u16,
    #[serde(default, skip_serializing_if = "folders::Look::is_default")]
    pub look: folders::Look,
    /// Modulators of the track and of its devices.
    #[serde(
        default,
        skip_serializing_if = "crate::audio::modulation::Modulators::is_empty"
    )]
    pub modulation: crate::audio::modulation::Modulators,
    /// What it records from.
    #[serde(default, skip_serializing_if = "takes::Setup::is_default")]
    pub record: takes::Setup,
    /// What of the track is deactivated.
    #[serde(default, skip_serializing_if = "rest::Rest::is_none")]
    pub rest: rest::Rest,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// Instruments side by side that play its notes in place of one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<Box<rig::Rig>>,
    /// Its automation lanes, and which curves are off.
    #[serde(default, skip_serializing_if = "lanes::Shelf::is_default")]
    pub strands: lanes::Shelf,
    /// What part of the music it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stem: Option<stemtypes::Type>,
    /// Automation clips in its slots.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sweeps: Vec<Option<launcher::Sweep>>,
}

pub struct Media {
    pub path: PathBuf,
    /// The rate of its frames.
    pub rate: Rate,
    pub frames: u64,
    bytes: u64,
    pub peaks: media::Peaks,
    /// Rendered audio behind the file at `path`.
    layout: media::Layout,
    // Own the private scratch file through edits, undo and async renders.
    _scratch: Option<TempPath>,
    loaded: bank::Loaded,
    /// What was converted for engines at other rates.
    turned: media::fine::Caches,
}

#[derive(Clone)]
pub struct Track {
    pub lane: Lane,
    pub media: Arc<Media>,
    /// What its clips of audio play, if it has notes as well.
    pub tape: Option<Arc<Media>>,
    /// Samples of its instrument.
    pub bank: bank::Bank,
    /// Its notes have another tempo than the audio kept of them, which had this
    /// many frames. Only while a change of tempo is under way.
    pub stale: Option<u64>,
    /// In the copy for an engine at another rate: the clips as `laid` has them
    /// in the project, if that is not how they are kept. See `session/cast.rs`.
    pub(crate) laid: Option<Arc<[Clip]>>,
}

#[derive(Clone)]
pub struct Session {
    pub play: notefx::Play,
    pub launcher: launcher::Launcher,
    pub routing: crate::audio::routing::Routing,
    pub markers: Vec<Marker>,
    /// Tempo curve and meters. Takes the place of `markers` once it is used.
    pub tempo: tempo::Tempo,
    pub meter: u8,
    pub quantum: u32,
    pub tracks: Vec<Track>,
    pub bpm: Bpm,
    pub master: f32,
    pub bus_gain: f32,
    pub extra_groups: Vec<f32>,
    pub folders: Vec<folders::Folder>,
    /// Named places, in order of time.
    pub cues: Vec<range::Flag>,
    pub info: Box<range::Info>,
    /// The rate that it is played and exported at. All of its frames count at
    /// that of files all the same, see `session/cast.rs`.
    pub chosen: Rate,
    /// What its frames are counted at. Belongs to the running program: files and
    /// the editor count at the rate of files, the engine at its own.
    pub rate: Rate,
    /// Part of the arrangement that looped playback repeats, instead of all of
    /// it. Belongs to the running program and is not saved.
    pub cycle: Option<(u64, u64)>,
    /// Controllers that belong to this project.
    pub mappings: Vec<control::Mapping>,
    /// Knobs that all tracks share.
    pub globals: Box<globals::Globals>,
    /// Its key, and where that changes.
    pub tonal: Box<key::Tonal>,
    /// Automation lanes of the buses and of the project.
    pub strands: Box<lanes::Shared>,
    /// Types of its channels, and what is still being taken apart.
    pub stems: Box<stems::Shared>,
    /// How clips are stretched that have not been before, unless as usual.
    pub stretching: Option<stretch::Mode>,
    /// In a part of a project: tracks outside of it that something in it
    /// listens to, which are there by name only.
    pub outside: Vec<(u16, String)>,
    /// In the copy for an engine at another rate: the project that it is of.
    pub(crate) origin: Option<Arc<cast::Origin>>,
    /// In a copy that has less of the song: where that ends for whoever follows
    /// how far it is. Never kept.
    pub counted: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mappings: Vec<control::Mapping>,
    #[serde(default, skip_serializing_if = "notefx::Play::is_default")]
    play: notefx::Play,
    #[serde(default, skip_serializing_if = "launcher::Launcher::is_default")]
    launcher: launcher::Launcher,
    #[serde(
        default,
        skip_serializing_if = "crate::audio::routing::Routing::is_default"
    )]
    routing: crate::audio::routing::Routing,
    #[serde(default)]
    markers: Vec<Marker>,
    #[serde(default = "common_time")]
    meter: u8,
    #[serde(default = "one_beat")]
    quantum: u32,
    #[serde(default = "unity")]
    bus_gain: f32,
    #[serde(default)]
    extra_groups: Vec<f32>,
    bpm: Bpm,
    master: f32,
    tracks: Vec<(Lane, u64)>,
    /// Tracks with clips of audio beside their notes, and the size of what those
    /// play. It follows the audio of the tracks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tapes: Vec<(usize, u64)>,
    #[serde(default, skip_serializing_if = "bank::Listing::is_empty")]
    samples: bank::Listing,
    // Left out while unused, so that earlier builds read the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    folders: Vec<folders::Folder>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cues: Vec<range::Flag>,
    #[serde(default, skip_serializing_if = "range::Info::is_default")]
    info: Box<range::Info>,
    #[serde(default, skip_serializing_if = "tempo::Tempo::is_default")]
    tempo: tempo::Tempo,
    /// Sizes of the plug-in states behind the audio, for those that are too long
    /// to stand in here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    states: Vec<u64>,
    #[serde(default, skip_serializing_if = "globals::Globals::is_default")]
    globals: Box<globals::Globals>,
    #[serde(default, skip_serializing_if = "key::Tonal::is_default")]
    tonal: Box<key::Tonal>,
    #[serde(default, skip_serializing_if = "lanes::Shared::is_default")]
    strands: Box<lanes::Shared>,
    #[serde(default, skip_serializing_if = "stems::Shared::is_default")]
    stems: Box<stems::Shared>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stretching: Option<stretch::Mode>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    outside: Vec<(u16, String)>,
    /// Originals of audio at other rates, whose frames come last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    originals: Vec<media::fine::Listing>,
    /// The rate that it plays at, if that is not the one of files. An earlier
    /// version would play it at another one, and does not open it.
    #[serde(default, skip_serializing_if = "is_file")]
    rate: Rate,
}
fn is_file(rate: &Rate) -> bool {
    *rate == Rate::FILE
}

impl Lane {
    /// With every setting where it is on a new track, and nothing to play.
    pub(crate) fn blank(name: String) -> Self {
        Self {
            modular: Default::default(),
            routing: Default::default(),
            has_appended_audio: false,
            sound: Default::default(),
            plugin: None,
            bypass: false,
            players: vec![],
            feed: None,
            group: 0,
            pan_curve: vec![],
            stepped: false,
            follow: 0,
            slots: None,
            chain: vec![],
            depth: 0.,
            pan_depth: 0.,
            period: 1.,
            voice: Voice::Sine,
            swing: 0,
            name,
            clips: vec![],
            volume: 0.75,
            pan: 0.,
            mute: false,
            solo: false,
            fx: Fx::Dry,
            cutoff: 2400.,
            notes: vec![],
            sequence: None,
            effect_print: None,
            send: 0.,
            comp_group: 0,
            bus: false,
            duck: false,
            automation: vec![],
            curves: vec![],
            midi: Default::default(),
            folder: 0,
            look: Default::default(),
            modulation: Default::default(),
            record: Default::default(),
            rest: Default::default(),
            comment: String::new(),
            strands: Default::default(),
            rig: None,
            stem: None,
            sweeps: vec![],
        }
    }
}

impl Track {
    /// All of some audio, which other tracks may share.
    pub(crate) fn whole(name: String, media: Arc<Media>) -> Self {
        Self::shared(name, media, 0)
    }
    fn new(name: String, media: Media, start: u64) -> Self {
        Self::shared(name, Arc::new(media), start)
    }
    fn shared(name: String, media: Arc<Media>, start: u64) -> Self {
        let clip = Clip {
            start,
            offset: 0,
            len: media.frames,
            ..Clip::default()
        };
        let lane = Lane {
            clips: vec![clip],
            ..Lane::blank(name)
        };
        Self {
            lane,
            media,
            tape: None,
            bank: vec![],
            stale: None,
            laid: None,
        }
    }

    #[allow(dead_code)] // Only Classic records one take at a time.
    pub fn take(path: &Path, start: u64) -> Result<Self> {
        // A take may be edited outside the app. Freeze the session's copy.
        let mut scratch = NamedTempFile::new()?;
        io::copy(&mut File::open(path)?, &mut scratch)?;
        let tmp = scratch.path().to_owned();
        let media = inspect(&tmp, Some(scratch.into_temp_path()))?;
        ensure!(
            media.frames + start <= MAX_FRAMES,
            "Take exceeds timeline; kept at {}",
            path.display()
        );
        Ok(Self::new("Recorded take".into(), media, start))
    }

    pub fn split(&mut self, index: usize, frame: u64) -> bool {
        let clips = &mut self.lane.clips;
        let Some(c) = clips.get_mut(index) else {
            return false;
        };
        if frame <= c.start || frame >= c.end() {
            return false;
        }
        let right = Clip {
            start: frame,
            offset: c.offset + frame - c.start,
            len: c.end() - frame,
            ..c.clone()
        };
        c.len = frame - c.start;
        clips.insert(index + 1, right);
        true
    }
}

fn inspect(path: &Path, scratch: Option<TempPath>) -> Result<Media> {
    let found = wave::open(path)?;
    let frames = found.frames;
    ensure!(
        (1..=MAX_MEDIA).contains(&frames),
        "Invalid or empty 48 kHz stereo media"
    );
    // Before there is any room for so much of it.
    ensure!(found.whole()?, "Incomplete stereo audio");
    let mut reader = media::Reader::plain(found);
    let mut peaks = Vec::with_capacity(frames.div_ceil(PEAK as u64) as usize);
    let mut block = vec![0f32; PEAK * 2 * 16];
    for at in (0..frames).step_by(block.len() / 2) {
        let n = (frames - at).min(block.len() as u64 / 2) as usize;
        let block = &mut block[..n * 2];
        reader.read(at, block)?;
        for window in block.chunks(PEAK * 2) {
            ensure!(
                window.iter().all(|x| x.is_finite()),
                "Non-finite sample in audio"
            );
            peaks.push(window.iter().fold(0f32, |p, x| p.max(x.abs())));
        }
    }
    Ok(Media {
        path: path.into(),
        rate: Rate::FILE,
        frames,
        bytes: path.metadata()?.len(),
        peaks: peaks.into(),
        layout: Default::default(),
        _scratch: scratch,
        loaded: Default::default(),
        turned: Default::default(),
    })
}

pub(crate) fn create(
    name: String,
    fill: impl FnOnce(&mut wave::Writer) -> Result<()>,
) -> Result<Track> {
    let temp = NamedTempFile::new()?;
    let mut wav = wave::Writer::new(temp.reopen()?, 0)?;
    fill(&mut wav)?;
    wav.finalize()?;
    let path = temp.path().to_owned();
    let media = inspect(&path, Some(temp.into_temp_path()))?;
    Ok(Track::new(name, media, 0))
}

/// An audio file as one track at the start of the timeline. More channels than
/// two are mixed down.
pub fn import(path: &Path) -> Result<Track> {
    let (mut tracks, _) = decode::tracks(path, Default::default(), Rate::FILE, &Default::default())?;
    tracks.pop().context("This file holds no audio")
}

/// The recording of a space for a convolver, from any audio file. A file with
/// four channels holds what each side gives to each side.
pub fn import_space(path: &Path) -> Result<crate::audio::sound::impulse::Impulse> {
    use crate::audio::sound::impulse::{Impulse, LONGEST};
    let read = |layout| decode::decode(path, layout, &Default::default());
    let mut file = read(decode::Layout::Split)?;
    if !matches!(file.parts.len(), 1 | 4) {
        file = read(decode::Layout::Mix)?;
    }
    let mut sides = vec![];
    for part in &file.parts {
        // Some silence before the first sound may still be cut off.
        let frames = part.media.frames.min(LONGEST as u64 * 2);
        let mut pcm = vec![0f32; frames as usize * 2];
        part.media.reader()?.read(0, &mut pcm)?;
        sides.push(pcm);
    }
    let name = decode::stem(path);
    let [a, b, c, d] = &sides[..] else {
        return Impulse::new(&name, &sides[0]);
    };
    // Each part holds its one channel on both sides.
    let four: Vec<f32> = (0..a.len() / 2)
        .flat_map(|i| [a, b, c, d].map(|side| side[i * 2]))
        .collect();
    Impulse::wide(&name, &four)
}

/// A track for audio that holds nothing yet.
pub fn import_rest() -> Result<Track> {
    let mut t = create("Audio".into(), |w| {
        w.write_sample(0f32)?;
        Ok(w.write_sample(0f32)?)
    })?;
    t.lane.clips = vec![Clip::blank()];
    Ok(t)
}
fn one_beat() -> u32 {
    1
}
fn unity() -> f32 {
    1.
}
fn common_time() -> u8 {
    4
}
impl Default for Session {
    fn default() -> Self {
        Self {
            tracks: vec![],
            play: Default::default(),
            launcher: Default::default(),
            routing: Default::default(),
            meter: 4,
            markers: vec![],
            tempo: Default::default(),
            bpm: Bpm::whole(120),
            quantum: 1,
            master: 0.8,
            bus_gain: 1.,
            extra_groups: vec![],
            folders: vec![],
            cues: vec![],
            info: Default::default(),
            chosen: Rate::FILE,
            rate: Rate::FILE,
            cycle: None,
            mappings: vec![],
            globals: Default::default(),
            tonal: Default::default(),
            strands: Default::default(),
            stems: Default::default(),
            stretching: None,
            outside: vec![],
            origin: None,
            counted: None,
        }
    }
}

impl Session {
    pub fn group_gain(&self, id: u16) -> f32 {
        if id == 0 {
            self.bus_gain
        } else {
            self.extra_groups
                .get(id as usize - 1)
                .copied()
                .unwrap_or(1.)
        }
    }
    pub fn end(&self) -> u64 {
        self.tracks
            .iter()
            .flat_map(|t| &t.lane.clips)
            .map(Clip::end)
            .max()
            .unwrap_or(0)
    }

    /// What looped playback repeats.
    pub fn cycle_range(&self) -> (u64, u64) {
        let end = self.end();
        self.cycle
            .map(|(a, b)| (a, b.min(end)))
            .filter(|(a, b)| a + 256 <= *b)
            .unwrap_or((0, end))
    }

    pub fn demo() -> Result<Self> {
        use std::f32::consts::TAU;
        let mut session = Self::default();
        for (i, name) in ["Kick", "Bass", "Chords", "Hi-hat"].iter().enumerate() {
            let track = create(name.to_string(), |w| {
                let mut seed = 31u32;
                for n in 0..RATE * 16 {
                    let beat = n as f32 / (RATE / 2) as f32;
                    let t = beat.fract() * 0.5;
                    let hz = [55., 43.6535, 65.4064, 48.9994][(beat as usize / 4) % 4];
                    let x = match i {
                        0 => {
                            (TAU * (49. * t + 2.4 * (1. - (-52. * t).xexp()))).xsin()
                                * (-12. * t).xexp()
                                * 0.55
                        }
                        1 => (TAU * hz * t).xsin() * (t * 40.).min(1.) * (-6. * t).xexp() * 0.43,
                        2 => {
                            [4., 4.7568, 6.]
                                .iter()
                                .map(|f| (TAU * hz * f * t).xsin())
                                .sum::<f32>()
                                * (t * 9.).min(1.)
                                * (-10. * t).xexp()
                                * 0.18
                        }
                        _ => {
                            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                            (seed as i32 as f32 / i32::MAX as f32)
                                * (-85. * (t % 0.25)).xexp()
                                * 0.14
                        }
                    };
                    w.write_sample(x)?;
                    w.write_sample(x)?;
                }
                Ok(())
            })?;
            session.tracks.push(track);
        }
        Ok(session)
    }

    /// Everything a project file says ahead of its audio, and the samples it
    /// holds. Every field is named here, so that a new one is never left out of
    /// files and project folders by mistake.
    fn manifest(&self) -> (Manifest, Vec<Arc<Media>>, crate::audio::plugins::Store) {
        let Self {
            // What is edited and saved counts at the rate of files.
            rate: _,
            origin: _,
            chosen,
            play,
            launcher,
            routing,
            meter,
            markers,
            tempo,
            tracks,
            bpm,
            quantum,
            master,
            bus_gain,
            extra_groups,
            folders,
            cues,
            info,
            cycle: _, // Belongs to the running program.
            mappings,
            globals,
            tonal,
            strands,
            stems,
            stretching,
            outside,
            counted: _, // Only copies to render have this.
        } = self;
        let (samples, banked) = bank::Listing::new(tracks);
        let mut plain: Vec<Lane> = tracks.iter().map(|t| t.lane.clone()).collect();
        let mut routing = routing.clone();
        plain.iter_mut().for_each(Lane::thin);
        // Long states of plug-ins go behind everything else.
        let states = hosted::store_states(&mut plain, &mut routing);
        let mut strands = strands.clone();
        strands.rounds = tracks.iter().any(|t| t.lane.rounds_curves());
        let manifest = Manifest {
            originals: self.originals().into_iter().map(|o| o.0).collect(),
            mappings: mappings.clone(),
            samples,
            play: *play,
            launcher: launcher.clone(),
            routing,
            states: states.sizes(),
            meter: *meter,
            markers: markers.clone(),
            tempo: tempo.clone(),
            bpm: *bpm,
            quantum: *quantum,
            master: *master,
            bus_gain: *bus_gain,
            extra_groups: extra_groups.clone(),
            folders: folders.clone(),
            cues: cues.clone(),
            info: info.clone(),
            globals: globals.clone(),
            tonal: tonal.clone(),
            strands,
            stems: stems.clone(),
            stretching: *stretching,
            outside: outside.clone(),
            rate: *chosen,
            tracks: plain
                .into_iter()
                .zip(tracks.iter().map(|t| t.media.bytes))
                .collect(),
            tapes: mixed::tapes(tracks).map(|(i, m)| (i, m.bytes)).collect(),
        };
        (manifest, banked, states)
    }
    pub fn save(&self, path: &Path, replace: bool) -> Result<()> {
        ensure!(
            path.extension().is_some_and(|s| s == "tcs"),
            "Use a .tcs project filename"
        );
        atomic_file(path, replace, |out| self.write_to(out))
    }
    /// The bytes of the project file.
    fn write_to<W: Write>(&self, out: &mut W) -> Result<()> {
        self.pour(&mut snapshots::Whole(out))
    }
    /// The same, part by part. A snapshot keeps its audio elsewhere.
    fn pour(&self, out: &mut impl snapshots::Sink) -> Result<()> {
        let (manifest, banked, states) = self.manifest();
        ensure!(
            self.tracks.len() <= MAX_TRACKS,
            "A project holds up to {MAX_TRACKS} tracks"
        );
        out.write_all(match (self.has_events(), self.has_phrases()) {
            _ if self.stretches_anew() || self.has_acts() => ACTING,
            _ if self.has_carried() || self.layered() => ACTING,
            (true, _) => EVENTED,
            (_, true) => PHRASED,
            _ => MAGIC,
        })?;
        head::write(&manifest, out)?;
        let name = |i: usize| &self.tracks[i].lane.name;
        for (i, (t, (_, bytes))) in self.tracks.iter().zip(&manifest.tracks).enumerate() {
            let of = || format!("the audio of {}", name(i));
            ensure!(out.media(&of, &t.media)? == *bytes, "Media changed during save");
        }
        for ((i, m), (_, bytes)) in mixed::tapes(&self.tracks).zip(&manifest.tapes) {
            let of = || format!("the audio clips of {}", name(i));
            ensure!(out.media(&of, m)? == *bytes, "Media changed during save");
        }
        for m in &banked {
            let of = || {
                let has = |t: &&Track| t.bank.iter().any(|x| Arc::ptr_eq(x, m));
                let whose = self.tracks.iter().find(has);
                format!("a sample of {}", whose.map_or("a track", |t| &t.lane.name))
            };
            ensure!(out.media(&of, m)? == m.bytes, "Sample changed during save");
        }
        for state in states.all() {
            out.state(&|| "the settings of a plug-in or a wavetable".into(), state)?;
        }
        for (l, all) in self.originals() {
            out.fine(&|| format!("the original audio of {}", name(l.track)), &all)?;
        }
        Ok(())
    }
    /// What the audio of its tracks was made of, where that had another rate.
    fn originals(&self) -> Vec<(media::fine::Listing, Vec<media::fine::Fine>)> {
        let own = self.tracks.iter().enumerate();
        let own = own.flat_map(|(i, t)| t.media.originals(i, false));
        let tapes = mixed::tapes(&self.tracks);
        own.chain(tapes.flat_map(|(i, m)| m.originals(i, true))).collect()
    }

    pub fn open(path: &Path) -> Result<Self> {
        ensure!(path.is_file(), "Select a regular .tcs project file");
        if snapshots::is(path) {
            return snapshots::open(path);
        }
        let mut input = BufReader::new(File::open(path)?);
        let left = input.get_ref().metadata()?.len().saturating_sub(8);
        let m = Self::head(&mut input, left)?;
        Self::tracks_of(m, input)
    }
    /// What stands before the audio of a project file, with its own checks.
    /// `left` bytes follow its mark.
    fn head(input: &mut impl Read, left: u64) -> Result<Manifest> {
        let mut buf = [0; 8];
        input.read_exact(&mut buf)?;
        if &buf == b"TRKCRF01" {
            bail!("Browser project: export WAV stems in the preview and import those here. Original left intact.");
        }
        ensure!(
            !buf.starts_with(b"TCSTUD") || FORMS.contains(&&buf),
            "{NEWER}"
        );
        ensure!(
            FORMS.contains(&&buf),
            "Not a TrackCraft desktop session"
        );
        let m: Manifest = match &buf == PARTED {
            true => read_parted(&head::text(input, left)?)?,
            false => head::read(input, left)?,
        };
        ensure!(
            (1..=32).contains(&m.meter)
                && m.bpm.valid()
                && (0.0..=1.5).contains(&m.master)
                && (0.0..=2.0).contains(&m.bus_gain)
                && m.routing.valid()
                && m.play.valid()
                && m.launcher.valid()
                && control::valid(&m.mappings)
                && m.globals.valid()
                && timing::valid(&m.markers)
                && m.tonal.valid()
                && m.strands.valid()
                && m.stems.valid()
                && m.tempo.valid(m.bpm)
                && (m.markers.is_empty() || m.tempo.is_default())
                && matches!(m.quantum, 0 | 1 | 2 | 4)
                && m.extra_groups.len() < MAX_GROUPS
                && m.extra_groups.iter().all(|x| (0.0..=2.).contains(x))
                && m.tracks.len() <= MAX_TRACKS,
            "Bad project settings"
        );
        Ok(m)
    }
    /// The tracks with their audio, which follows.
    fn tracks_of(m: Manifest, mut input: impl Read) -> Result<Self> {
        let mut buf = [0; 8];
        let mut strands = m.strands;
        strands.rounds = false;
        let mut session = Self {
            play: m.play,
            launcher: m.launcher,
            routing: m.routing,
            meter: m.meter,
            markers: m.markers,
            tempo: m.tempo,
            tracks: vec![],
            bpm: m.bpm,
            quantum: m.quantum,
            master: m.master,
            bus_gain: m.bus_gain,
            extra_groups: m.extra_groups,
            folders: m.folders,
            cues: m.cues,
            info: m.info,
            chosen: m.rate,
            rate: Rate::FILE,
            cycle: None,
            mappings: m.mappings,
            globals: m.globals,
            tonal: m.tonal,
            strands,
            stems: m.stems,
            stretching: m.stretching,
            outside: m.outside,
            origin: None,
            counted: None,
        };
        mixed::check(&m.tapes, &m.tracks)?;
        for (mut lane, bytes) in m.tracks {
            ensure!(!lane.clips.is_empty(), "Track must contain a clip");
            ensure!(
                bytes <= MAX_MEDIA * 8 + 4096
                    && (0.0..=2.0).contains(&lane.volume)
                    && (-1.0..=1.0).contains(&lane.pan)
                    && lane.valid_studio_settings()
                    && lane.routing.valid()
                    && lane.midi.valid()
                    && lane.record.valid()
                    && lane.modular.valid()
                    && lane.sound.valid()
                    && lane.valid_plugins()
                    && rest::fits(&lane.comment)
                    && lane.pan_curve.windows(2).all(|w| w[0].0 < w[1].0)
                    && lane
                        .pan_curve
                        .iter()
                        .all(|&(x, y)| x <= MAX_FRAMES && (-1.0..=1.).contains(&y))
                    && lane.comp_group <= 16
                    && (0.0..=1.0).contains(&lane.send)
                    && lane.automation.windows(2).all(|w| w[0].0 < w[1].0)
                    && lane
                        .automation
                        .iter()
                        .all(|&(x, y)| x <= MAX_FRAMES && (0.0..=2.).contains(&y))
                    && crate::audio::automation::valid(&lane.curves)
                    && launcher::sweeps::valid(&lane.sweeps)
                    && lane.modulation.valid()
                    && lane.rig.as_ref().is_none_or(|r| r.valid())
                    && lane.strands.valid()
                    && edits::valid_notes(&lane.notes)
                    && (30.0..=20000.0).contains(&lane.cutoff),
                "Invalid track settings"
            );
            let mut file = NamedTempFile::new()?;
            ensure!(
                io::copy(&mut input.by_ref().take(bytes), &mut file)? == bytes,
                "Truncated project audio"
            );
            let path = file.path().to_owned();
            let media = inspect(&path, Some(file.into_temp_path()))?;
            let mut available = media.frames;
            if let Some(seq) = &lane.sequence {
                if !lane.has_appended_audio && lane.effect_print.is_none() {
                    ensure!(
                        seq.frames() + seq.sample.map_or(0, |x| x.len) == media.frames,
                        "Sequence media length mismatch"
                    );
                    available = seq.frames();
                }
            }
            let map: Arc<[Section]> = match lane.clips.iter().any(|c| c.flow.is_some()) {
                true => session.sections().into(),
                false => Default::default(),
            };
            lane.clips.iter_mut().for_each(|c| c.attach(&map));
            ensure!(lane.fill(), "Linked clips have different events");
            let held = available;
            // Those that play a tape are looked at once that is there.
            for c in lane.all_clips().filter(|c| !c.audio) {
                // Along a changing tempo it has the length that this gives it.
                let room = match (&c.flow, &lane.sequence) {
                    // Repeats may go on for as long as the timeline does.
                    (_, Some(_)) if c.repeat().is_some() => MAX_FRAMES * 2,
                    // So may a clip whose events have a timeline of their own.
                    (_, None) if c.reel.is_some() => MAX_FRAMES * 2,
                    (Some(f), Some(seq)) if held < media.frames || seq.sample.is_none() => {
                        f.frame(seq.ticks() as f64)
                    }
                    (Some(_), _) => 0,
                    (None, _) => held,
                };
                let most = match c.flow.is_some() || c.repeat().is_some() || c.reel.is_some() {
                    true => room,
                    false => media.frames,
                };
                ensure!(
                    c.len > 0
                        && crate::audio::automation::valid_to(room, &c.curves)
                        && c.level.valid()
                        && c.brace.is_none_or(|(a, b)| a < b)
                        && c.elastic.as_ref().is_none_or(|w| w.valid(c, media.frames))
                        && c.takes.as_ref().is_none_or(|t| t.valid(most))
                        && [c.fade_in, c.fade_out]
                            .into_iter()
                            .flatten()
                            .all(|(a, b)| a < b && b <= most)
                        && c.len <= room
                        && c.offset <= room - c.len
                        && c.start <= MAX_FRAMES - c.len
                        && c.valid_launch()
                        && c.valid_view(lane.sequence.as_ref(), lane.swing)
                        && c.valid_reel(media.frames)
                        && (c.reel.is_none() || lane.sequence.is_none())
                        && rest::fits(&c.comment),
                    "Invalid clip placement"
                );
            }
            session.tracks.push(Track {
                lane,
                media: Arc::new(media),
                tape: None,
                bank: vec![],
                stale: None,
                laid: None,
            });
        }
        mixed::read(&m.tapes, &mut input, &mut session.tracks)?;
        m.samples.read(&mut input, &mut session.tracks)?;
        session.take_states(&crate::audio::plugins::Store::read(&m.states, &mut input)?);
        for l in &m.originals {
            let sheet = media::fine::load(l, &mut input)?;
            let t = session.tracks.get_mut(l.track).context("Invalid original audio")?;
            let media = match l.tape {
                true => t.tape.as_mut().context("Invalid original audio")?,
                false => &mut t.media,
            };
            let media = Arc::get_mut(media).context("Invalid original audio")?;
            media.with_originals(l, sheet)?;
        }
        ensure!(input.read(&mut buf)? == 0, "Unexpected data after session");
        crate::audio::routing::check(&session)?;
        session.check_whole()?;
        session.settle_folders();
        session.settle_plugins();
        Ok(session)
    }
}

/// The edit list of a file whose mark does not say which words it uses. Taken
/// only if none of them would be lost: what this version would write for it has
/// to say everything that is there.
fn read_parted(header: &[u8]) -> Result<Manifest> {
    use serde_json::Value;
    fn kept(old: &Value, new: &Value) -> bool {
        match (old, new) {
            (Value::Object(a), Value::Object(b)) => {
                a.iter().all(|(k, x)| b.get(k).is_some_and(|y| kept(x, y)))
            }
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| kept(x, y))
            }
            _ => std::mem::discriminant(old) == std::mem::discriminant(new),
        }
    }
    let old: Value = serde_json::from_slice(header)?;
    let m: Manifest = serde_json::from_slice(header).ok().context(NEWER)?;
    ensure!(kept(&old, &serde_json::to_value(&m)?), "{NEWER}");
    Ok(m)
}

/// Swap a small note of the program for a new version, without waiting for the
/// disk. Whoever reads it finds the old one or the new one, also when the
/// program dies. The window must never stall for that on a busy disk.
pub fn swap_file(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let mut tmp = NamedTempFile::new_in(dir.unwrap_or(Path::new(".")))?;
    write(tmp.as_file_mut())?;
    tmp.persist(path)?;
    Ok(())
}
pub fn atomic_file(
    path: &Path,
    replace: bool,
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = NamedTempFile::new_in(dir)?;
    write(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    File::open(dir)?.sync_all()?;
    Ok(())
}
