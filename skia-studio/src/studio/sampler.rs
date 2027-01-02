// SPDX-License-Identifier: GPL-3.0-or-later
//! Pages of the sampler and the drum machine beyond their first ones: the map
//! of zones over keys and velocities, the waveform with its markers, what else
//! a zone can do, slices, and a mixer for pads. Files with several samples are
//! read and written from here, too.
//!
//! Whatever the pointer does on a picture has keys as well: `Key` lists them,
//! and `commands.rs` binds them while the picture is on show. A drag works on
//! a copy of the instrument, and lands in the project as one step.
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        instruments::{percussion, Origin, Own, Way, CHOKES, MUTE, SOLO, UNCHOKED, VALUES},
    },
    session::{
        analysis::{self, Cuts, Pitch, Trigger},
        decode,
        interchange::{
            multisample::{self, Format, Program, Sound},
            Report,
        },
    },
};

#[path = "hearing.rs"]
mod hearing;
use hearing::{Ask, Chosen, Offer, HOWS};

// ----------------------------------------------------------------- samples

/// A sample as it was read, with what was found in it.
pub(super) struct Heard {
    pub name: String,
    pub media: Arc<Media>,
    pub pitch: Option<Pitch>,
    /// Loop, and length in quarter notes, if it has them.
    turn: Option<(u64, u64)>,
    beats: f32,
}
/// What the loader hands back.
pub(super) enum Done {
    Samples(Vec<Heard>, usize),
    Sound(Box<Sound>, Vec<Program>),
    Saved(PathBuf),
    /// A file for other programs, and what stays behind.
    Shared(PathBuf, Report),
    Pitches(Offer),
    /// A zone as it was and as it should be, and what to say then.
    Zone(Box<(Zone, Zone)>, String),
}
/// Seconds of a sample that are listened to for its pitch.
const LISTEN: u64 = 8;

/// Read a sample and listen to it.
pub(super) fn hear(path: &Path) -> Result<Heard> {
    let (name, media) = bank::load(path)?;
    let info = decode::open(path).ok().flatten().map(|s| s.info().clone());
    let sound = media.samples(0, media.frames.min(RATE as u64 * LISTEN))?;
    let mut pitch = analysis::pitch(&sound).filter(|p| p.certainty >= Pitch::LEAST);
    let (mut turn, mut beats) = (None, None);
    if let Some(info) = info {
        let scale = RATE as f64 / info.rate.max(1) as f64;
        let place = |v: u64| ((v as f64 * scale).round() as u64).min(media.frames);
        turn = info.hint.region.map(|(a, b)| (place(a), place(b)));
        beats = info.hint.length(info.frames.unwrap_or(0), info.rate);
        // Many files say that they are at middle C without meaning it.
        if let (None, Some(root)) = (pitch, info.hint.root.filter(|k| *k != 60)) {
            pitch = Some(Pitch {
                key: root.into(),
                certainty: 1.,
            });
        }
    }
    // What has a pitch throughout is hardly a loop, unless its file says so.
    let tuned = pitch.is_some_and(|p| p.certainty > 0.85);
    if beats.is_none() && !tuned && (RATE as u64..RATE as u64 * 60).contains(&media.frames) {
        let found = analysis::beats(&media, (0, media.frames), None)?;
        beats = found.filter(|b| b.certainty > 0.55).map(|b| b.count);
    }
    Ok(Heard {
        name,
        media,
        pitch,
        turn: turn.filter(|(a, b)| a < b),
        beats: beats.unwrap_or(0.).clamp(0., 4_096.) as f32,
    })
}
/// Zones for samples: from the notes in their names, or else from the pitches
/// that were heard, or else a key for each.
pub(super) fn lay_out(all: &[Heard]) -> Vec<Zone> {
    let named = all.iter().any(|h| zones::label(&h.name).note.is_some());
    let tuned = !named && all.iter().all(|h| h.pitch.is_some());
    let name = |h: &Heard| match h.pitch.filter(|_| tuned) {
        Some(p) => format!("{} {}", h.name, key_name(p.root().0)),
        None => h.name.clone(),
    };
    let files: Vec<_> = all.iter().map(|h| (name(h), h.media.frames)).collect();
    let mut out = zones::map(&files);
    for (z, h) in out.iter_mut().zip(all) {
        z.name = h.name.chars().take(80).collect();
        if let Some(p) = h.pitch {
            tune(z, p, tuned);
        }
        z.beats = h.beats;
        if let Some((a, b)) = h.turn {
            z.repeat = Some((a, b.min(z.end))).filter(|(a, b)| a < b);
        }
    }
    out
}
/// Bring a zone in tune with what was heard. A name may be an octave off, but
/// never a few cents, so unless `whole` is set only those count.
fn tune(z: &mut Zone, p: Pitch, whole: bool) {
    let (root, cents) = p.root();
    if whole {
        (z.root, z.cents) = (root, cents);
        return;
    }
    let apart = p.key - z.root as f64;
    let octaves = (apart / 12.).round() * 12.;
    if (apart - octaves).abs() <= 0.5 {
        z.cents = ((octaves - apart) * 100.).round() as i16;
    }
}
/// A name in a folder that no file has yet.
fn free_file(dir: &Path, name: &str, ending: &str) -> Result<PathBuf> {
    let fine = |c: char| c.is_alphanumeric() || " -_#".contains(c);
    let name: String = name.chars().filter(|c| fine(*c)).take(40).collect();
    let name = match name.trim() {
        "" => "Sampler",
        name => name,
    };
    (1..1_000)
        .map(|n| match n {
            1 => dir.join(format!("{name}.{ending}")),
            n => dir.join(format!("{name} {n}.{ending}")),
        })
        .find(|p| !p.exists())
        .context("Too many files of this name")
}
/// What a loader does, away from the window.
pub(super) fn load(paths: &[PathBuf], target: Target, program: usize) -> Result<Done> {
    let first = paths.first().context("No file")?;
    if let Target::Sound | Target::Track = target {
        let sound = multisample::read(first, program, &Default::default())?;
        let font = Format::of(first) == Some(Format::Sf2);
        let programs = match font {
            true => multisample::programs(first)?,
            false => vec![],
        };
        return Ok(Done::Sound(Box::new(sound), programs));
    }
    let mut files = paths.to_vec();
    if target == Target::Folder {
        let folder = match first.is_dir() {
            true => Some(first.as_path()),
            false => first.parent(),
        };
        let folder = folder.context("No folder")?;
        files = std::fs::read_dir(folder)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && audio_file(p))
            .collect();
        files.sort();
        ensure!(!files.is_empty(), "No samples in this folder");
    }
    ensure!(
        files.len() <= MAX_ZONES,
        "A sampler holds up to {MAX_ZONES} samples"
    );
    if let [one] = files.as_slice() {
        return Ok(Done::Samples(vec![hear(one)?], 0));
    }
    // Decoding and listening take a while, so several at once.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let mut read: Vec<(usize, Result<Heard>)> = std::thread::scope(|s| {
        let work = || {
            let mut out = vec![];
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(f) = files.get(i) else { return out };
                out.push((i, hear(f)));
            }
        };
        let jobs: Vec<_> = (0..threads.clamp(1, 8)).map(|_| s.spawn(work)).collect();
        jobs.into_iter()
            .flat_map(|j| j.join().unwrap_or_default())
            .collect()
    });
    read.sort_by_key(|r| r.0);
    let count = files.len();
    let out: Vec<Heard> = read.into_iter().filter_map(|r| r.1.ok()).collect();
    ensure!(!out.is_empty(), "None of these files could be read");
    let failed = count - out.len();
    Ok(Done::Samples(out, failed))
}

// ------------------------------------------------------------------- state

/// Something with a place on the waveform.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    Start,
    End,
    LoopStart,
    LoopEnd,
    Fade,
    Slice(u16),
}
impl Heard {
    pub fn beats(&self) -> f32 {
        self.beats
    }
}
impl Mark {
    pub fn name(self) -> String {
        match self {
            Self::Start => "Start".into(),
            Self::End => "End".into(),
            Self::LoopStart => "Loop start".into(),
            Self::LoopEnd => "Loop end".into(),
            Self::Fade => "Crossfade".into(),
            Self::Slice(i) => format!("Slice {}", i + 2),
        }
    }
    /// Those a zone has, in the order they are stepped through.
    pub fn all(z: &Zone) -> Vec<Self> {
        let mut out = vec![Self::Start];
        if z.repeat.is_some() {
            out.extend([Self::LoopStart, Self::LoopEnd]);
            if !z.bounce {
                out.push(Self::Fade);
            }
        }
        out.push(Self::End);
        out.extend((0..z.marks.len()).map(|i| Self::Slice(i as u16)));
        out
    }
    /// Its frame.
    pub fn at(self, z: &Zone) -> Option<u64> {
        match self {
            Self::Start => Some(z.start),
            Self::End => Some(z.end),
            Self::LoopStart => z.repeat.map(|r| r.0),
            Self::LoopEnd => z.repeat.map(|r| r.1),
            Self::Fade => z.repeat.map(|r| r.1 - z.fade),
            Self::Slice(i) => z.marks.get(i as usize).copied(),
        }
    }
    /// Bring it as close to a frame as it may go.
    fn put(self, z: &mut Zone, at: u64, all: u64) {
        match self {
            Self::Start => {
                let most = z.repeat.map_or(z.end - 1, |r| r.0);
                z.start = at.min(most);
            }
            Self::End => {
                let least = z.repeat.map_or(z.start + 1, |r| r.1);
                z.end = at.clamp(least, all.max(least));
            }
            Self::LoopStart => {
                if let Some((a, b)) = &mut z.repeat {
                    *a = at.clamp(z.start, b.saturating_sub(64).max(z.start));
                }
            }
            Self::LoopEnd => {
                if let Some((a, b)) = &mut z.repeat {
                    let least = (*a + 64).min(z.end);
                    *b = at.clamp(least, z.end);
                }
            }
            Self::Fade => {
                if let Some((a, b)) = z.repeat {
                    z.fade = b.saturating_sub(at).min(Zone::room(z.start, a, b));
                }
            }
            Self::Slice(i) => {
                let i = i as usize;
                let low = match i {
                    0 => 1,
                    i => z.marks[i - 1] + 1,
                };
                let high = z.marks.get(i + 1).map_or(all, |m| *m).saturating_sub(1);
                if let Some(m) = z.marks.get_mut(i) {
                    let was = std::mem::replace(m, at.clamp(low, high.max(low)));
                    let to = *m;
                    // Its values go along.
                    z.carry_worth(was, to);
                }
            }
        }
        z.fade = z
            .repeat
            .map_or(0, |(a, b)| z.fade.min(Zone::room(z.start, a, b)));
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Low,
    High,
    Soft,
    Loud,
}
/// What one strip of the pad mixer has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fader {
    Name,
    Level,
    Pan,
    Mute,
    Solo,
}
/// Parts of the pictures that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Map,
    Zone(u16),
    Edge(u16, Side),
    Root(u16),
    /// The keyboard under the map.
    Keys,
    Wave,
    Mark(Mark),
    /// The whole sample above the waveform.
    Whole,
    Strip(u8, Fader),
    /// A slice on the waveform, and one of its values in the list.
    Cut(u16),
    Worth(u16, u8),
}
impl Part {
    /// Shape of the pointer over it, as the window counts them: an arrow, a
    /// hand, both ways across or up, all ways, and a cross.
    pub fn pointer(self) -> usize {
        match self {
            Self::Map => 0,
            Self::Edge(_, Side::Low | Side::High) | Self::Mark(_) | Self::Root(_) => 2,
            Self::Edge(..) | Self::Strip(_, Fader::Level) | Self::Cut(_) => 3,
            Self::Strip(_, Fader::Pan) | Self::Worth(..) => 2,
            Self::Zone(_) => 4,
            Self::Wave => 5,
            _ => 1,
        }
    }
}
/// Keys of both pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Move the zone over keys, or over velocities.
    Shift(i32),
    Lift(i32),
    /// Move one of its edges.
    Edge(Side, i32),
    Root(i32),
    Next(i32),
    Copy,
    Remove,
    Fill,
    Tuned,
    /// Choose the zone together with others, or all of them.
    Choose,
    All,
    Hear,
    /// Move the cursor by a hundredth of the view, or by a frame.
    Go(i32),
    Step(i32),
    /// Move the chosen marker the same way.
    Carry(i32),
    CarryStep(i32),
    Pick(i32),
    /// Put a marker at the cursor.
    Put(Mark),
    Slice,
    Unslice,
    Snap,
    Turns,
    FindLoop,
    Zoom(i32),
    Fit,
}

/// The waveform as it is drawn: the part of the sample, and the lowest and
/// highest level in each column.
#[derive(Default)]
struct Detail {
    of: (PathBuf, u64, u64, usize),
    columns: Vec<(f32, f32)>,
}
const STEPS: [(&str, f64); 6] = [
    ("1 bar", 4.),
    ("1/2", 2.),
    ("1/4", 1.),
    ("1/8", 0.5),
    ("1/16", 0.25),
    ("1/32", 0.125),
];
const PARTS: [usize; 9] = [2, 3, 4, 6, 8, 12, 16, 32, 64];

struct Drag {
    part: Part,
    from: (f32, f32),
    /// Where the picture is, and the instrument as it was.
    area: (f32, f32, f32, f32),
    base: Box<Patch>,
    /// Frame, key and velocity under the pointer at first.
    at: (u64, i32, i32),
    view: (u64, u64),
    moved: bool,
}
pub(super) struct State {
    /// Part of the sample on show. A length of zero shows all of it.
    view: (u64, u64),
    /// The sample that is about.
    of: Option<PathBuf>,
    pub cursor: u64,
    pub mark: Mark,
    pub snap: bool,
    /// Which setting of a stretch mode the card for that shows.
    pub stretch: usize,
    how: usize,
    sense: u8,
    step: usize,
    parts: usize,
    first: u8,
    trigger: usize,
    drag: Option<Drag>,
    /// The instrument while something is dragged.
    pub preview: Option<Box<Patch>>,
    detail: Detail,
    /// The drum that is drawn, and what it was drawn from.
    hit: (Vec<f32>, Vec<f32>),
    /// When the chosen zone was heard last, and on which key.
    pub heard: Option<(Instant, u8)>,
    /// The SF2 file that was read last: its file, presets, and the one here.
    font: Option<(PathBuf, Vec<Program>, usize)>,
    /// Zones that are worked on together, and pitches that were found.
    chosen: Chosen,
    offer: Option<Offer>,
    /// The slice on show in the list of them.
    pub cut: super::variants::Cut,
}
impl Default for State {
    fn default() -> Self {
        Self {
            view: (0, 0),
            of: None,
            cursor: 0,
            mark: Mark::Start,
            snap: true,
            stretch: 0,
            how: 0,
            sense: 50,
            step: 4,
            parts: 6,
            first: 36,
            trigger: 0,
            drag: None,
            preview: None,
            detail: Detail::default(),
            hit: Default::default(),
            heard: None,
            font: None,
            chosen: Chosen::default(),
            offer: None,
            cut: Default::default(),
        }
    }
}

/// The key, or velocity, at a place on the map.
fn key_at((x, _, w, _): (f32, f32, f32, f32), at: f32) -> i32 {
    ((at - x) / w.max(1.) * 128.).floor() as i32
}
fn velocity_at((_, y, _, h): (f32, f32, f32, f32), at: f32) -> i32 {
    127 - ((at - y) / h.max(1.) * 127.).floor() as i32
}
/// Move both ends of a range and keep its size.
fn slide(low: &mut u8, high: &mut u8, by: i32, least: i32) {
    let by = by.clamp(least - *low as i32, 127 - *high as i32);
    (*low, *high) = ((*low as i32 + by) as u8, (*high as i32 + by) as u8);
}
fn stretch(z: &mut Zone, side: Side, by: i32) {
    match side {
        Side::Low => z.low = shifted(z.low, by, 0, z.high),
        Side::High => z.high = shifted(z.high, by, z.low, 127),
        Side::Soft => z.soft = shifted(z.soft, by, 1, z.loud),
        Side::Loud => z.loud = shifted(z.loud, by, z.soft, 127),
    }
}
/// Let zones reach half way to their neighbours, so that every key plays one.
/// Zones with one range stay together.
fn fill(zones: &mut [Zone]) {
    let mut spans: Vec<(u8, u8)> = zones.iter().map(|z| (z.low, z.high)).collect();
    spans.sort_unstable();
    spans.dedup();
    let wide = |span: (u8, u8)| -> (u8, u8) {
        let before = spans.iter().map(|s| s.1).filter(|h| *h < span.0).max();
        let after = spans.iter().map(|s| s.0).filter(|l| *l > span.1).min();
        let low = before.map_or(0, |h| ((h as u16 + span.0 as u16) / 2 + 1) as u8);
        let high = after.map_or(127, |l| ((span.1 as u16 + l as u16) / 2) as u8);
        (low.min(span.0), high.max(span.1))
    };
    let wides: Vec<(u8, u8)> = spans.iter().map(|s| wide(*s)).collect();
    for z in zones {
        if let Ok(i) = spans.binary_search(&(z.low, z.high)) {
            (z.low, z.high) = wides[i];
        }
    }
}
/// Zones over the keys by their roots, each reaching half way to the next.
fn by_root(zones: &mut [Zone]) {
    let mut roots: Vec<u8> = zones.iter().map(|z| z.root).collect();
    roots.sort_unstable();
    roots.dedup();
    let middle = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
    for z in zones {
        let i = roots.binary_search(&z.root).unwrap_or(0);
        z.low = if i == 0 {
            0
        } else {
            middle(roots[i - 1], z.root) + 1
        };
        z.high = roots.get(i + 1).map_or(127, |next| middle(z.root, *next));
    }
}

/// What the pictures draw, apart from the instrument itself.
#[derive(Clone, Copy)]
pub struct Sight<'a> {
    pub view: (u64, u64),
    pub cursor: u64,
    pub mark: Mark,
    pub columns: &'a [(f32, f32)],
    pub hit: &'a [f32],
    /// Seconds since the chosen zone was last heard, and the key.
    pub heard: Option<(f32, u8)>,
    /// Zones that are chosen together.
    pub chosen: &'a [usize],
    pub cut: super::variants::Cut,
}
impl Editor {
    pub(super) fn sight(&self, z: Option<&Zone>, all: u64) -> Sight<'_> {
        let s = &self.more;
        let whole = (0, all.max(1));
        let view = if s.view.1 == 0 || z.is_none() {
            whole
        } else {
            s.view
        };
        Sight {
            view,
            cursor: s.cursor.min(all),
            mark: s.mark,
            columns: &s.detail.columns,
            hit: &s.hit.1,
            heard: s.heard.map(|(t, k)| (t.elapsed().as_secs_f32(), k)),
            chosen: &[],
            cut: s.cut,
        }
    }
}

// ------------------------------------------------------------------- pages

fn on_off(on: bool) -> &'static str {
    if on {
        "On"
    } else {
        "Off"
    }
}
impl Studio {
    /// The first controls of every page about one zone.
    fn zone_head(s: &Shown<'_>) -> Vec<Tool> {
        let count = s.patch.zones.len();
        let chosen = match count {
            0 => "-".into(),
            n => format!("{} of {n}", s.zone + 1),
        };
        vec![
            tool("Instrument", "Selected", chosen, false),
            tool("Instrument", "Listen", "", false),
        ]
    }
    pub(super) fn more_tools(&self, s: Shown<'_>) -> Vec<Tool> {
        let e = &self.midi.inst.more;
        let z = s.patch.zones.get(s.zone);
        let of = |f: &dyn Fn(&Zone) -> String| z.map_or("-".into(), f);
        let is = |f: fn(&Zone) -> bool| z.is_some_and(f);
        let group = |z: &Zone| match z.group {
            0 => "None".into(),
            n => n.to_string(),
        };
        let mut out = Self::zone_head(&s);
        match s.page {
            Page::Map => {
                let all = plural(s.patch.zones.len(), "zone");
                out.push(tool("Instrument", "Fill gaps", all, false));
                let lay = self.show_offer(Ask::Lay);
                let ready = lay.is_some();
                let lay = lay.unwrap_or_default();
                out.push(tool("Instrument", "Map by pitch", lay, ready));
                let chosen = self.show_chosen(s.patch.zones.len());
                out.push(tool("Together", "Zones", chosen, false));
                let offer = self.show_offer(Ask::Together);
                let ready = offer.is_some();
                let offer = offer.unwrap_or_default();
                out.push(tool("Together", "Find pitch", offer, ready));
                out.push(tool(
                    "Together",
                    "Shared group",
                    of(&group),
                    is(|z| z.group > 0),
                ));
            }
            Page::Wave => {
                let snap = if e.snap { "To zero" } else { "Off" };
                out.push(tool("Instrument", "Snap", snap, e.snap));
                let mark = of(&|z| match e.mark.at(z) {
                    Some(_) => e.mark.name(),
                    None => "-".into(),
                });
                out.push(tool("Marker", "Marker", mark, false));
                let at = of(&|z| e.mark.at(z).map_or("-".into(), seconds));
                out.push(tool("Marker", "Move", at, false));
                out.push(tool("Marker", "Cursor", seconds(e.cursor), false));
                let slices = of(&|z| plural(z.marks.len(), "cut"));
                out.push(tool("Marker", "Cut at cursor", slices, false));
                out.push(tool("Marker", "Remove marker", "", false));
            }
            Page::Setup => {
                let offer = self.show_offer(Ask::Zone);
                let ready = offer.is_some();
                let offer = offer.unwrap_or_else(|| of(&|z| key_name(z.root)));
                out.push(tool("Instrument", "Find pitch", offer, ready));
                out.push(tool(
                    "Instrument",
                    "Normalize",
                    of(&|z| format!("{:.1} dB", z.gain)),
                    false,
                ));
                let way = z.map_or(Way::Repitch, |z| z.way);
                out.push(tool(
                    "Playing",
                    "Plays as",
                    of(&|z| z.way.name().into()),
                    way != Way::Repitch,
                ));
                out.push(tool(
                    "Playing",
                    "Backwards",
                    of(&|z| on_off(z.turned).into()),
                    is(|z| z.turned),
                ));
                out.push(tool(
                    "Playing",
                    "Loop after key",
                    of(&|z| if z.leave { "Ends" } else { "Goes on" }.into()),
                    is(|z| z.leave),
                ));
                out.push(tool(
                    "Playing",
                    "Starts",
                    of(&|z| if z.late { "Key up" } else { "Key down" }.into()),
                    is(|z| z.late),
                ));
                out.push(tool(
                    "Playing",
                    "Find loop",
                    of(&|z| on_off(z.repeat.is_some()).into()),
                    false,
                ));
                out.push(tool(
                    "Playing",
                    "Shared group",
                    of(&group),
                    is(|z| z.group > 0),
                ));
                for (i, (name, unit)) in [
                    ("Low keys", "key"),
                    ("High keys", "key"),
                    ("Soft", "step"),
                    ("Loud", "step"),
                ]
                .into_iter()
                .enumerate()
                {
                    let text = of(&|z| match z.fades[i] {
                        0 => "Hard".into(),
                        n => plural(n as usize, unit),
                    });
                    out.push(tool("Blend", name, text, z.is_some_and(|z| z.fades[i] > 0)));
                }
                out.push(tool(
                    "Blend",
                    "Chance",
                    of(&|z| chance(z.chance)),
                    is(|z| z.chance.is_some()),
                ));
                out.push(tool(
                    "Choke",
                    "Group",
                    of(&|z| match z.choke {
                        0 => "None".into(),
                        n => n.to_string(),
                    }),
                    is(|z| z.choke > 0),
                ));
                out.push(tool(
                    "Choke",
                    "Cut off by",
                    of(&|z: &Zone| choked(z.choked_by)),
                    is(|z| z.choked_by > 0),
                ));
                let own = z.and_then(|z| z.own);
                let part = |f: fn(&Own) -> String| own.map_or("-".into(), |o| f(&o));
                let ms = |t: f32| match t {
                    t if t >= 1_000. => format!("{:.2} s", t / 1_000.),
                    t => format!("{} ms", (t * 10.).round() / 10.),
                };
                let group = "Own envelope";
                out.push(tool(
                    group,
                    "Own envelope",
                    on_off(own.is_some()),
                    own.is_some(),
                ));
                let on = own.is_some();
                let times = own.map(|o| [o.attack, o.hold, o.decay]);
                for (i, name) in ["Attack", "Hold", "Decay"].into_iter().enumerate() {
                    let text = times.map_or("-".into(), |t| ms(t[i]));
                    out.push(tool(group, name, text, on));
                }
                out.push(tool(
                    group,
                    "Sustain",
                    part(|o| format!("{}%", o.sustain.round())),
                    on,
                ));
                let text = own.map_or("-".into(), |o| ms(o.release));
                out.push(tool(group, "Release", text, on));
            }
            Page::Slices => {
                out.push(tool("Cut", "Cut at", HOWS[e.how], false));
                out.push(tool("Cut", "Sensitivity", format!("{}%", e.sense), false));
                out.push(tool("Cut", "Slice length", STEPS[e.step].0, false));
                out.push(tool("Cut", "Parts", PARTS[e.parts], false));
                let cuts = of(&|z| plural(z.marks.len(), "cut"));
                out.push(tool("Cut", "Find slices", cuts, false));
                out.push(tool("Cut", "Clear slices", "", false));
                out.push(tool("To keys", "First key", key_name(e.first), false));
                let trigger = Trigger::ALL[e.trigger];
                out.push(tool("To keys", "Each key", trigger.name(), e.trigger > 0));
                out.push(tool("To keys", "Lay on keys", "", false));
                out.push(tool("To keys", "Write notes", "", false));
                let beats = of(&|z| match z.beats {
                    0. => "Unknown".into(),
                    b => format!("{}", (b * 100.).round() / 100.),
                });
                out.push(tool("Playing", "Beats", beats, is(|z| z.beats > 0.)));
                let bpm = of(&|z| match z.beats {
                    0. => "-".into(),
                    b => {
                        let seconds = (z.end - z.start) as f64 / RATE as f64;
                        format!("{:.1}", b as f64 * 60. / seconds)
                    }
                });
                out.push(tool("Playing", "Find tempo", bpm, false));
                out.push(tool(
                    "Playing",
                    "Plays",
                    of(&|z| z.pick.name().into()),
                    is(|z| z.pick != Default::default()),
                ));
                out.push(tool(
                    "Playing",
                    "In tune",
                    of(&|z| on_off(z.tuned).into()),
                    is(|z| z.tuned),
                ));
                let known = of(&|z| {
                    let all = z.slices();
                    let known = all.iter().filter(|s| z.tone(s.0, s.1).is_some()).count();
                    format!("{known} of {}", all.len())
                });
                out.push(tool("Playing", "Find pitches", known, false));
                out.extend(self.slice_values(&s));
            }
            Page::Mixer => {
                out.clear();
                let at = |i: usize| crate::audio::instruments::pad_place(s.pad, i);
                let layout = s.patch.kind.layout();
                let show = |i: usize| layout.param(at(i)).show(s.patch.at(at(i)));
                let changed = |i: usize| s.patch.at(at(i)) != layout.param(at(i)).default;
                let chain = self.pad_chain_name(s.pad);
                let on = chain.is_some();
                let chain = chain.unwrap_or("Add".into());
                out.push(tool("Instrument", "Chain", chain, on));
                let own = if on { "Add device" } else { "Own sound" };
                out.push(tool("Instrument", "Effects", own, false));
                let name = format!("Pad {}", s.pad + 1);
                let bank = format!("{} of {}", s.pad / BANK + 1, PADS / BANK);
                out.push(tool("Instrument", "Bank", bank, false));
                out.push(tool("Pad strip", "Strip", name, false));
                for (i, name) in STRIP {
                    out.push(tool("Pad strip", name, show(i), changed(i)));
                }
            }
            _ => out.clear(),
        }
        out
    }
    /// Apply a control of these pages. `i` counts from the first after the
    /// page and the kind of instrument.
    pub(super) fn more_page(&mut self, i: usize, d: i32, fine: bool) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let (page, zone, pad, count) = (s.page, s.zone, s.pad, s.patch.zones.len());
        if page == Page::Mixer {
            return match i {
                0 => self.pad_chain(d),
                1 => self.pad_effects(),
                2 => {
                    self.midi.inst.pad = self.pad_turn(pad, BANK, d)?;
                    self.inst_hear();
                    Ok(())
                }
                3 => {
                    self.midi.inst.pad = self.pad_turn(pad, 1, d)?;
                    self.inst_hear();
                    Ok(())
                }
                _ => {
                    let k = STRIP.get(i - 4).context("Control changed")?.0;
                    let at = crate::audio::instruments::pad_place(pad, k);
                    self.inst_param(i + 2, at, d, fine)
                }
            };
        }
        match i {
            0 => {
                ensure!(count > 0, "Add a sample first, or drop files here");
                let next = self.zone_turn(zone, d)?;
                self.inst_pick(next);
                return Ok(());
            }
            1 => {
                self.inst_hear();
                return Ok(());
            }
            _ => {}
        }
        match (page, i) {
            (Page::Slices, 2) => {
                let how = &mut self.midi.inst.more.how;
                *how = choices::pick(*how, d, HOWS.len(), |i| HOWS[i])?;
            }
            (Page::Slices, 3) => {
                let by = if fine { 1 } else { 5 };
                let s = &mut self.midi.inst.more.sense;
                *s = (*s as i32 + by * d).clamp(0, 100) as u8;
            }
            (Page::Slices, 4) => {
                let s = &mut self.midi.inst.more.step;
                *s = choices::pick(*s, d, STEPS.len(), |i| STEPS[i].0)?;
            }
            (Page::Slices, 5) => {
                let s = &mut self.midi.inst.more.parts;
                *s = choices::pick(*s, d, PARTS.len(), |i| PARTS[i].to_string())?;
            }
            (Page::Slices, 8) => {
                let s = &mut self.midi.inst.more.first;
                *s = shifted(*s, d, 0, 120);
            }
            (Page::Wave, 2) => self.more_key(Key::Snap)?,
            (Page::Wave, 5) => self.more_key(if fine { Key::Step(d) } else { Key::Go(d) })?,
            _ => {
                ensure!(count > 0, "Add a sample first, or drop files here");
                return self.zone_tool(page, i, d, fine, zone);
            }
        }
        Ok(())
    }
    fn zone_tool(&mut self, page: Page, at: usize, d: i32, fine: bool, zone: usize) -> Result<()> {
        let i = match page {
            Page::Setup => *SETUP.get(at).context("Control changed")?,
            _ => at,
        };
        match (page, i) {
            (Page::Map, 2) => self.more_key(Key::Fill),
            (Page::Map, 3) => self.pitch_ask(Ask::Lay, d),
            (Page::Map, 4) => self.more_key(Key::All),
            (Page::Map, 5) => self.pitch_ask(Ask::Together, d),
            (Page::Map, 6) => self.zones_group(Ask::Together, i + 2, d),
            (Page::Wave, 3) => self.more_key(Key::Pick(d)),
            (Page::Wave, 4) => self.more_key(match fine {
                true => Key::CarryStep(d),
                false => Key::Carry(d),
            }),
            (Page::Wave, 6) => self.more_key(Key::Slice),
            (Page::Wave, 7) => self.more_key(Key::Unslice),
            (Page::Setup, 2) => self.pitch_ask(Ask::Zone, d),
            (Page::Setup, 22) => self.zones_group(Ask::Zone, at + 2, d),
            (Page::Setup, 3) => self.zone_normal(zone),
            (Page::Setup, 8) => self.more_key(Key::FindLoop),
            (Page::Setup, _) => self.inst_turn(at + 2, "Zone updated", |p| {
                let z = p.zones.get_mut(zone).context("Select a zone")?;
                setup(z, i, d, fine)
            }),
            (Page::Slices, 6) => self.slice_find(zone),
            (Page::Slices, 7) => self.zone_change(zone, "Slices cleared", |z| {
                z.marks.clear();
                z.tones.clear();
                z.tidy_worth();
                Ok(())
            }),
            (Page::Slices, 9) => {
                let e = &mut self.midi.inst.more;
                let all = Trigger::ALL;
                e.trigger = choices::pick(e.trigger, d, all.len(), |i| all[i].name())?;
                self.slice_triggers(zone)
            }
            (Page::Slices, 10) => self.slice_keys(zone),
            (Page::Slices, 11) => self.slice_notes(zone),
            (Page::Slices, 12) => self.inst_turn(i + 2, "Length in beats set", |p| {
                let z = p.zones.get_mut(zone).context("Select a zone")?;
                let by = if fine { 0.25 } else { 1. } * d as f32;
                z.beats = (z.beats + by).clamp(0., 4_096.);
                Ok(())
            }),
            (Page::Slices, 13) => self.zone_tempo(zone),
            (Page::Slices, 14) => self.slice_pick(zone, i + 2, d),
            (Page::Slices, 15) => self.zone_change(zone, "", |z| {
                z.tuned = !z.tuned;
                Ok(())
            }),
            (Page::Slices, 16) => self.slice_names(),
            (Page::Slices, 17..) => self.slice_value(i - 17, i + 2, d, fine),
            _ => Ok(()),
        }
    }
    /// The setting behind a control of these pages. `i` counts as above.
    pub(super) fn more_target(&self, s: Shown<'_>, i: usize) -> Option<usize> {
        let k = STRIP.get(i.checked_sub(4)?)?.0;
        (s.page == Page::Mixer).then(|| crate::audio::instruments::pad_place(s.pad, k))
    }

    /// The setting behind a part of a pad's strip, for modulators.
    pub(in crate::studio) fn more_param(&self, part: Part) -> Option<(Owner, Param)> {
        let Part::Strip(pad, fader) = part else {
            return None;
        };
        let k = match fader {
            Fader::Name => return None,
            Fader::Level => 7,
            Fader::Pan => 8,
            Fader::Mute => MUTE,
            Fader::Solo => SOLO,
        };
        let kind = self.inst()?.patch.kind;
        let at = crate::audio::instruments::pad_place(pad as usize, k);
        let id = kind.layout().id(at);
        let param = self.on_track(Param::Patch { kind, id });
        let owner = Owner::Track(self.now.track);
        auto::info(&self.now.session, owner, &param).map(|_| (owner, param))
    }

    // ---------------------------------------------------- what zones can do

    fn zone_change(
        &mut self,
        zone: usize,
        status: &str,
        change: impl FnOnce(&mut Zone) -> Result<()>,
    ) -> Result<()> {
        self.midi.inst.last = None;
        self.patch_edit(status, |p, _| {
            change(p.zones.get_mut(zone).context("Select a zone")?)
        })
    }
    /// The chosen zone and its sample.
    fn zone_now(&self) -> Result<(Zone, Arc<Media>)> {
        let s = self.inst().context("Open the sampler's pages first")?;
        let z = s.patch.zones.get(s.zone).context("Add a sample first")?;
        let media = s.bank.get(z.sample as usize).context("Missing sample")?;
        Ok((z.clone(), media.clone()))
    }
    /// The part of a sample that the page is about: its place in the bank of the
    /// track, its frames and a name. The slice with the mark, or the sample of
    /// the pad on show.
    pub(in crate::studio) fn slice_here(&self) -> Result<(usize, (u64, u64), String)> {
        let s = self.inst().context("Open the pages of a sampler or drum machine first")?;
        if s.patch.kind == audio::instruments::Kind::Drums {
            let pad = s.patch.pads.get(s.pad).context("Choose a pad first")?;
            let k = pad.sample.context("This pad has no sample")? as usize;
            let media = s.bank.get(k).context("Missing sample")?;
            let name = s.patch.pad_name(s.pad).unwrap_or_default();
            return Ok((k, (0, media.frames), name));
        }
        let (z, _) = self.zone_now()?;
        let slices = z.slices();
        let at = s.sight.mark.at(&z).unwrap_or(z.start);
        let k = slices.iter().rposition(|p| p.0 <= at).unwrap_or(0);
        let part = slices[k];
        let name = match slices.len() {
            1 => z.name.clone(),
            _ => format!("{} {:02}", z.name, k + 1),
        };
        Ok((z.sample as usize, part, name.trim().into()))
    }
    fn zone_normal(&mut self, zone: usize) -> Result<()> {
        let (z, media) = self.zone_now()?;
        let mut peak = 0f32;
        for from in (z.start..z.end).step_by(1 << 16) {
            let part = media.samples(from, (z.end - from).min(1 << 16))?;
            peak = peak.max(analysis::peak(&part));
        }
        ensure!(peak > 1e-6, "This sample is silent");
        let gain = analysis::normal(peak);
        self.zone_change(zone, "", |z| {
            z.gain = gain;
            Ok(())
        })?;
        self.status = format!("Peak at 0 dB with {gain:+.1} dB   •   Ctrl+Z to undo");
        Ok(())
    }
    fn zone_loop(&mut self, zone: usize) -> Result<()> {
        let (z, media) = self.zone_now()?;
        if z.beats > 0. {
            // A loop in tempo repeats as a whole.
            return self.zone_change(zone, "All of it repeats", |z| {
                (z.repeat, z.fade) = (Some((z.start, z.end)), 0);
                Ok(())
            });
        }
        let len = (z.end - z.start).min(RATE as u64 * 30);
        let sound = media.samples(z.start, len)?;
        let key = z.root as f64 - z.cents as f64 / 100.;
        let t = analysis::turn(&sound, key);
        let t = t.context("Nothing in this sample repeats well. Set the loop by hand")?;
        self.zone_change(zone, "", |z| {
            z.repeat = Some((z.start + t.from, z.start + t.to));
            (z.bounce, z.fade) = (false, t.fade);
            Ok(())
        })?;
        self.status = format!(
            "Loop of {}   •   Ends fit to {:.0}%   •   Ctrl+Z to undo",
            seconds(t.to - t.from),
            t.fit * 100.
        );
        Ok(())
    }
    fn zone_tempo(&mut self, zone: usize) -> Result<()> {
        let (z, media) = self.zone_now()?;
        let found = analysis::beats(&media, (z.start, z.end), None)?;
        let found = found.context("No beat was found. Set the number of beats by hand")?;
        self.zone_change(zone, "", |z| {
            z.beats = found.count as f32;
            Ok(())
        })?;
        self.status = format!(
            "{} beats at {:.1} BPM   •   {:.0}% sure   •   Ctrl+Z to undo",
            found.count,
            found.bpm,
            found.certainty * 100.
        );
        Ok(())
    }

    // -------------------------------------------------------------- slices

    fn slice_find(&mut self, zone: usize) -> Result<()> {
        if self.midi.inst.more.how == HOWS.len() - 1 {
            return self.slice_line();
        }
        let (z, media) = self.zone_now()?;
        let e = &self.midi.inst.more;
        let how = match e.how {
            0 => Cuts::Onsets(e.sense),
            1 => Cuts::Beats(STEPS[e.step].1),
            _ => Cuts::Parts(PARTS[e.parts]),
        };
        let marks = analysis::cuts(&media, &z, how)?;
        let count = marks.len() + 1;
        self.zone_change(zone, "", |z| {
            z.marks = marks;
            z.tidy_worth();
            Ok(())
        })?;
        self.status = format!("{count} slices   •   Lay on keys gives each a key of its own");
        Ok(())
    }
    /// Give every slice of the chosen zone a zone of its own.
    fn slice_keys(&mut self, zone: usize) -> Result<()> {
        let (z, _) = self.zone_now()?;
        let e = &self.midi.inst.more;
        let (first, trigger) = (e.first, Trigger::ALL[e.trigger]);
        let mut slices = analysis::apart(&z, &z.marks, first, trigger)?;
        // Slices are cut where they are, without a rise of their own.
        slices.iter_mut().for_each(|s| s.way = Way::Repitch);
        let count = slices.len();
        self.midi.inst.last = None;
        self.patch_edit("", |p, _| {
            ensure!(
                p.zones.len() + count - 1 <= MAX_ZONES,
                "A sampler holds up to {MAX_ZONES} zones"
            );
            p.zones.splice(zone..zone + 1, slices);
            Ok(())
        })?;
        self.midi.inst.zone = zone;
        self.status = format!("{count} slices on keys   •   Write notes replays the loop");
        Ok(())
    }
    /// The zones that play slices of the same sample as this one.
    fn slice_mates(&self, zone: usize) -> Vec<usize> {
        let Some(s) = self.inst() else { return vec![] };
        let Some(z) = s.patch.zones.get(zone) else {
            return vec![];
        };
        let all = s.patch.zones.iter().enumerate();
        let mut out: Vec<usize> = all
            .filter(|(_, o)| o.sample == z.sample && o.low == o.high && !o.late)
            .map(|(i, _)| i)
            .collect();
        out.sort_by_key(|i| s.patch.zones[*i].start);
        out
    }
    /// Have slices that are laid out already play in the chosen way.
    fn slice_triggers(&mut self, zone: usize) -> Result<()> {
        let trigger = Trigger::ALL[self.midi.inst.more.trigger];
        let mates = self.slice_mates(zone);
        if mates.len() < 2 {
            self.status = format!("Each key: {}", trigger.name());
            return Ok(());
        }
        let s = self.inst().context("Control changed")?;
        let zones = &s.patch.zones;
        let last = mates.iter().map(|i| zones[*i].end).max().unwrap_or(0);
        let starts: Vec<u64> = mates.iter().map(|i| zones[*i].start).collect();
        let status = format!("Each key: {}", trigger.name());
        self.inst_turn(11, &status, |p| {
            for (k, i) in mates.iter().enumerate() {
                let end = starts.get(k + 1).copied().unwrap_or(last);
                let z = &mut p.zones[*i];
                if z.start < end {
                    trigger.set(z, end, last);
                }
            }
            Ok(())
        })
    }
    /// Notes that play the slices as the loop had them.
    fn slice_notes(&mut self, zone: usize) -> Result<()> {
        let mates = self.slice_mates(zone);
        ensure!(mates.len() > 1, "Lay the slices on keys first");
        let s = self.inst().context("Control changed")?;
        let zones: Vec<Zone> = mates.iter().map(|i| s.patch.zones[*i].clone()).collect();
        let sum: f32 = zones.iter().map(|z| z.beats).sum();
        let song = &self.now.session;
        let clip = song.tracks[self.now.track].lane.clips.get(self.now.clip);
        let from = clip.map_or(self.cursor, |c| c.start);
        let last = zones.iter().map(|z| z.end).max().unwrap_or(0);
        let long = last - zones[0].start;
        // Without a tempo of its own, it plays as fast as it was recorded.
        let beats = match sum > 0. {
            true => (sum as f64 * 4.).round() / 4.,
            false => song.quarters(from, from + long),
        };
        let notes = analysis::replay(&zones, beats);
        let bars = ((beats / 4.).ceil() as u32).max(1);
        ensure!(bars <= session::MAX_BARS, "The loop is too long for a clip");
        self.midi.inst.last = None;
        // The clips of a track are what every chain on it plays.
        self.midi_edit("", |seq| {
            if seq.bars < bars {
                seq.resize(bars);
            }
            let end = (beats * session::PPQ as f64).round() as u32;
            // The loop takes the place of what is there now, and only there.
            seq.notes.retain(|n| n.tick >= end);
            seq.notes.extend(notes);
            seq.tidy();
            Ok(())
        })?;
        self.status = format!(
            "Notes for {} slices written   •   Ctrl+Z to undo",
            zones.len()
        );
        Ok(())
    }

    // ---------------------------------------------------------------- keys

    /// Which picture takes keys now.
    pub fn more_shown(&self) -> Option<Page> {
        let page = self.inst()?.page;
        matches!(page, Page::Map | Page::Wave).then_some(page)
    }
    pub fn more_key(&mut self, k: Key) -> Result<()> {
        let s = self.inst().context("Open the sampler's pages first")?;
        let (zone, count) = (s.zone, s.patch.zones.len());
        if k == Key::Snap {
            let snap = &mut self.midi.inst.more.snap;
            *snap = !*snap;
            self.status = match *snap {
                true => "Markers snap to where the sound crosses zero",
                false => "Markers go to any frame",
            }
            .into();
            return Ok(());
        }
        ensure!(count > 0, "Add a sample first, or drop files here");
        match k {
            Key::Next(d) => {
                let next = self.zone_turn(zone, d)?;
                self.inst_pick(next);
                return Ok(());
            }
            Key::Hear => {
                self.inst_hear();
                return Ok(());
            }
            Key::Choose => {
                self.zone_toggle(zone);
                return Ok(());
            }
            Key::All => {
                self.zones_all();
                return Ok(());
            }
            Key::FindLoop => return self.zone_loop(zone),
            Key::Fill => {
                self.midi.inst.last = None;
                return self.patch_edit("Zones reach their neighbours", |p, _| {
                    fill(&mut p.zones);
                    Ok(())
                });
            }
            Key::Tuned => return self.pitch_ask(Ask::Lay, 1),
            Key::Copy => {
                self.midi.inst.last = None;
                self.patch_edit("Zone doubled", |p, _| {
                    ensure!(count < MAX_ZONES, "A sampler holds up to {MAX_ZONES} zones");
                    let mut z = p.zones[zone].clone();
                    z.id = 0;
                    p.zones.insert(zone + 1, z);
                    Ok(())
                })?;
                self.midi.inst.zone = zone + 1;
                return Ok(());
            }
            Key::Remove => {
                self.midi.inst.last = None;
                self.midi.inst.zone = zone.min(count.saturating_sub(2));
                return self.patch_edit("Zone removed", |p, _| {
                    p.zones.remove(zone);
                    Ok(())
                });
            }
            _ => {}
        }
        if matches!(
            k,
            Key::Shift(_) | Key::Lift(_) | Key::Edge(..) | Key::Root(_)
        ) {
            self.inst_turn(100, "", |p| {
                let z = p.zones.get_mut(zone).context("Select a zone")?;
                match k {
                    Key::Shift(d) => {
                        let was = z.low as i32;
                        slide(&mut z.low, &mut z.high, d, 0);
                        // The root goes along, so that it sounds the same.
                        z.root = shifted(z.root, z.low as i32 - was, 0, 127);
                    }
                    Key::Lift(d) => slide(&mut z.soft, &mut z.loud, d, 1),
                    Key::Edge(side, d) => stretch(z, side, d),
                    Key::Root(d) => z.root = shifted(z.root, d, 0, 127),
                    _ => {}
                }
                Ok(())
            })?;
            self.say_zone();
            return Ok(());
        }
        self.marker_do(k, zone)
    }
    /// The keys move this marker from now on.
    pub(in crate::studio) fn mark_choose(&mut self, mark: Mark) {
        self.midi.inst.more.mark = mark;
    }
    fn say_zone(&mut self) {
        let Some(s) = self.inst() else { return };
        if let Some(z) = s.patch.zones.get(s.zone) {
            self.status = format!(
                "{}   •   {} to {}   •   Root {}   •   Velocity {} to {}",
                z.name,
                key_name(z.low),
                key_name(z.high),
                key_name(z.root),
                z.soft,
                z.loud
            );
        }
    }
    /// What the view shows, never empty.
    fn wave_view(&self, all: u64) -> (u64, u64) {
        let v = self.midi.inst.more.view;
        match v.1 {
            0 => (0, all.max(1)),
            len => (v.0.min(all.saturating_sub(len)), len.min(all.max(1))),
        }
    }
    fn marker_do(&mut self, k: Key, zone: usize) -> Result<()> {
        let (z, media) = self.zone_now()?;
        let all = media.frames;
        let view = self.wave_view(all);
        let far = |d: i32| view.1.div_ceil(100) as i64 * d as i64;
        let moved = |at: u64, by: i64| (at as i64 + by).clamp(0, all as i64) as u64;
        let cursor = self.midi.inst.more.cursor.min(all);
        let mark = self.midi.inst.more.mark;
        match k {
            Key::Go(d) => self.wave_goto(moved(cursor, far(d)), all),
            Key::Step(d) => self.wave_goto(moved(cursor, d as i64), all),
            Key::Pick(d) => {
                let marks = Mark::all(&z);
                let next = choices::turn(&marks, &mark, d, |m| m.name())?;
                self.midi.inst.more.mark = next;
                if let Some(at) = next.at(&z) {
                    self.wave_goto(at, all);
                    self.status = format!("{}   •   {}", next.name(), seconds(at));
                }
            }
            Key::Carry(_) | Key::CarryStep(_) => {
                let at = mark.at(&z).context("Choose a marker first")?;
                let to = match k {
                    Key::Carry(d) => self.snapped(&media, moved(at, far(d)), Some(at))?,
                    Key::CarryStep(d) => moved(at, d as i64),
                    _ => at,
                };
                self.wave_put(zone, mark, to, all)?;
            }
            Key::Put(mark) => {
                let to = self.snapped(&media, cursor, None)?;
                if matches!(mark, Mark::LoopStart | Mark::LoopEnd) && z.repeat.is_none() {
                    self.zone_change(zone, "Loop on", |z| {
                        let end = z.end;
                        z.repeat = Some(match mark {
                            Mark::LoopStart => (to.clamp(z.start, end - 1), end),
                            _ => (z.start, to.clamp(z.start + 1, end)),
                        });
                        Ok(())
                    })?;
                }
                self.midi.inst.more.mark = mark;
                self.wave_put(zone, mark, to, all)?;
            }
            Key::Slice => {
                let to = self.snapped(&media, cursor, None)?;
                ensure!(0 < to && to < all, "Move the cursor inside the sample");
                let i = z.marks.partition_point(|m| *m < to);
                ensure!(z.marks.get(i) != Some(&to), "There is a cut here already");
                ensure!(
                    z.marks.len() < crate::audio::instruments::MAX_MARKS,
                    "Too many cuts"
                );
                self.zone_change(zone, "Cut added", |z| {
                    z.marks.insert(i, to);
                    Ok(())
                })?;
                self.midi.inst.more.mark = Mark::Slice(i as u16);
            }
            Key::Unslice => {
                self.zone_change(zone, "", |z| match mark {
                    Mark::Slice(i) if (i as usize) < z.marks.len() => {
                        z.marks.remove(i as usize);
                        z.tidy_worth();
                        Ok(())
                    }
                    Mark::LoopStart | Mark::LoopEnd | Mark::Fade if z.repeat.is_some() => {
                        (z.repeat, z.fade) = (None, 0);
                        Ok(())
                    }
                    _ => anyhow::bail!("Choose a cut or a loop marker first"),
                })?;
                self.midi.inst.more.mark = match mark {
                    Mark::Slice(i) if i > 0 => Mark::Slice(i - 1),
                    _ => Mark::Start,
                };
                self.status = "Marker removed".into();
            }
            Key::Turns => self.inst_turn(18, "", |p| {
                turn_loop(p.zones.get_mut(zone).context("Select a zone")?, 1)
            })?,
            Key::Zoom(d) => self.wave_zoom(cursor, d as f64, all),
            Key::Fit => self.midi.inst.more.view = (0, 0),
            _ => {}
        }
        Ok(())
    }
    fn wave_goto(&mut self, at: u64, all: u64) {
        let (from, len) = self.wave_view(all);
        let e = &mut self.midi.inst.more;
        e.cursor = at.min(all);
        if len < all && !(from..=from + len).contains(&at) {
            let from = at.saturating_sub(len / 2).min(all - len);
            e.view = (from, len);
        }
        self.status = format!("Cursor   •   {}", seconds(at));
    }
    /// Show less for a `d` above zero, around a frame that stays where it is.
    fn wave_zoom(&mut self, around: u64, d: f64, all: u64) {
        let (from, len) = self.wave_view(all);
        let next = (len as f64 * 1.5f64.powf(-d)).round().max(64.) as u64;
        if next >= all {
            self.midi.inst.more.view = (0, 0);
            return;
        }
        let inside = (from..=from + len).contains(&around);
        let around = if inside { around } else { from + len / 2 };
        let share = (around - from) as f64 / len.max(1) as f64;
        let first = around as f64 - share * next as f64;
        self.midi.inst.more.view = ((first.max(0.) as u64).min(all - next), next);
    }
    /// The nearest place where the sound crosses zero, if that is wanted. Not
    /// the one it comes from.
    fn snapped(&self, media: &Media, at: u64, from: Option<u64>) -> Result<u64> {
        if !self.midi.inst.more.snap || at == 0 || at >= media.frames {
            return Ok(at);
        }
        const REACH: u64 = 512;
        let first = at.saturating_sub(REACH);
        let len = (media.frames - first).min(REACH * 2);
        let part = media.samples(first, len)?;
        let to = first + analysis::crossing(&part, at - first, REACH);
        Ok(if from == Some(to) { at } else { to })
    }
    fn wave_put(&mut self, zone: usize, mark: Mark, to: u64, all: u64) -> Result<()> {
        self.inst_turn(101, "", |p| {
            let z = p.zones.get_mut(zone).context("Select a zone")?;
            mark.put(z, to, all);
            Ok(())
        })?;
        let (z, _) = self.zone_now()?;
        if let Some(at) = mark.at(&z) {
            self.wave_goto(at, all);
            self.status = format!("{}   •   {}", mark.name(), seconds(at));
        }
        Ok(())
    }

    // ------------------------------------------------------------- pointer

    fn picture(&self, part: Part) -> Option<(f32, f32, f32, f32)> {
        let mut all = self.hits.iter();
        let h = all.find(|h| h.action == Action::Sampler(part))?;
        Some((h.x, h.y, h.w, h.h))
    }
    fn frame_at((x, _, w, _): (f32, f32, f32, f32), view: (u64, u64), at: f32) -> u64 {
        let share = ((at - x) / w.max(1.)).clamp(0., 1.) as f64;
        view.0 + (share * view.1 as f64).round() as u64
    }
    pub(in crate::studio) fn more_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        let s = self.inst().context("Control changed")?;
        let base = Box::new(s.patch.clone());
        let count = base.zones.len();
        let area = match part {
            Part::Map | Part::Zone(_) | Part::Edge(..) | Part::Root(_) => Part::Map,
            Part::Wave | Part::Mark(_) => Part::Wave,
            part => part,
        };
        let rows = self.slice_rows();
        let area = self.picture(area).unwrap_or((x, y, 1., 1.));
        let mut view = (0, 1);
        match part {
            Part::Zone(i) | Part::Edge(i, _) | Part::Root(i) => {
                ensure!((i as usize) < count, "Control changed");
                self.midi.inst.zone = i as usize;
                if self.midi.roll.mods.ctrl {
                    self.zone_toggle(i as usize);
                    return Ok(());
                }
                if !self.zones_chosen().contains(&(i as usize)) {
                    self.midi.inst.more.chosen = Chosen::default();
                }
                self.say_zone();
            }
            Part::Keys => {
                let key = key_at(area, x).clamp(0, 127) as u8;
                return self.key_heard(key);
            }
            Part::Wave | Part::Mark(_) | Part::Whole => {
                let (_, media) = self.zone_now()?;
                view = self.wave_view(media.frames);
                match part {
                    Part::Mark(m) => self.midi.inst.more.mark = m,
                    Part::Whole => {
                        // Look where it was clicked.
                        let at = Self::frame_at(area, (0, media.frames), x);
                        let from = at.saturating_sub(view.1 / 2);
                        let from = from.min(media.frames - view.1.min(media.frames));
                        if view.1 < media.frames {
                            self.midi.inst.more.view = (from, view.1);
                        }
                        view = (0, media.frames);
                    }
                    _ => {
                        let at = Self::frame_at(area, view, x);
                        self.wave_goto(at, media.frames);
                    }
                }
            }
            Part::Strip(pad, fader) => {
                self.midi.inst.pad = pad as usize;
                let at = |k| crate::audio::instruments::pad_place(pad as usize, k);
                match fader {
                    Fader::Name => {
                        self.inst_hear();
                        return Ok(());
                    }
                    Fader::Mute => return self.inst_param(200, at(MUTE), 1, false),
                    Fader::Solo if self.solo_ends() => {
                        let lane = mixer::Lane::Pad(self.now.track, self.way(), pad);
                        return self.solo_inside(lane, true);
                    }
                    Fader::Solo => return self.inst_param(201, at(SOLO), 1, false),
                    _ => {}
                }
            }
            Part::Cut(i) => self.slice_press(i as usize, None),
            Part::Worth(i, _) => self.slice_press(i as usize, rows.map(|r| *r.start())),
            Part::Map => return Ok(()),
        }
        self.midi.inst.more.drag = Some(Drag {
            part,
            from: (x, y),
            area,
            base,
            at: (
                Self::frame_at(area, view, x),
                key_at(area, x),
                velocity_at(area, y),
            ),
            view,
            moved: false,
        });
        Ok(())
    }
    /// True while something is dragged.
    pub(in crate::studio) fn more_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(mut d) = self.midi.inst.more.drag.take() else {
            return false;
        };
        let (dx, dy) = (x - d.from.0, y - d.from.1);
        d.moved |= dx.abs().max(dy.abs()) >= 2.;
        if d.moved {
            if let Err(e) = self.more_drag(&d, x, y) {
                self.status = format!("{e:#}");
            }
        }
        self.midi.inst.more.drag = Some(d);
        true
    }
    fn more_drag(&mut self, d: &Drag, x: f32, y: f32) -> Result<()> {
        let mut p = d.base.clone();
        let by = (key_at(d.area, x) - d.at.1, velocity_at(d.area, y) - d.at.2);
        match d.part {
            Part::Zone(i) => {
                let z = &mut p.zones[i as usize];
                let was = z.low as i32;
                slide(&mut z.low, &mut z.high, by.0, 0);
                z.root = shifted(z.root, z.low as i32 - was, 0, 127);
                slide(&mut z.soft, &mut z.loud, by.1, 1);
            }
            Part::Edge(i, side) => {
                let across = matches!(side, Side::Low | Side::High);
                let by = if across { by.0 } else { by.1 };
                stretch(&mut p.zones[i as usize], side, by);
            }
            Part::Root(i) => {
                let z = &mut p.zones[i as usize];
                z.root = shifted(z.root, by.0, 0, 127);
            }
            Part::Mark(m) => {
                let (_, media) = self.zone_now()?;
                let zone = self.midi.inst.zone.min(p.zones.len() - 1);
                // It keeps its distance to the pointer, which may hold it by
                // its label.
                let by = Self::frame_at(d.area, d.view, x) as i64 - d.at.0 as i64;
                let from = m.at(&p.zones[zone]).context("Control changed")?;
                let to = (from as i64 + by).clamp(0, media.frames as i64) as u64;
                let to = self.snapped(&media, to, None)?;
                m.put(&mut p.zones[zone], to, media.frames);
                self.midi.inst.more.cursor = to;
                self.midi.inst.more.preview = Some(p);
                self.status = format!("{}   •   {}", m.name(), seconds(to));
                return Ok(());
            }
            Part::Wave => {
                let (_, media) = self.zone_now()?;
                let to = Self::frame_at(d.area, d.view, x);
                self.wave_goto(to, media.frames);
                return Ok(());
            }
            Part::Whole => {
                let (_, media) = self.zone_now()?;
                let len = self.wave_view(media.frames).1;
                if len < media.frames {
                    let at = Self::frame_at(d.area, d.view, x);
                    let from = at.saturating_sub(len / 2).min(media.frames - len);
                    self.midi.inst.more.view = (from, len);
                }
                return Ok(());
            }
            Part::Strip(pad, fader) => {
                let k = if fader == Fader::Pan { 8 } else { 7 };
                let at = crate::audio::instruments::pad_place(pad as usize, k);
                let param = p.kind.layout().param(at);
                let share = match fader {
                    Fader::Pan => (x - d.from.0) / d.area.2.max(1.),
                    _ => (d.from.1 - y) / d.area.3.max(1.),
                };
                let next = (param.norm(p.at(at)) + share).clamp(0., 1.);
                // Whole steps, as the controls have them.
                p.put(at, (param.plain(next) * 10.).round() / 10.);
                self.status = format!("{}   •   {}", param.name, param.show(p.at(at)));
                self.midi.inst.more.preview = Some(p);
                return Ok(());
            }
            Part::Cut(i) | Part::Worth(i, _) => {
                let zone = self.midi.inst.zone.min(p.zones.len() - 1);
                let z = &mut p.zones[zone];
                let (which, by) = match d.part {
                    Part::Worth(_, which) => (which as usize, (x - d.from.0) / d.area.2.max(1.)),
                    // From the lowest to the highest over the picture.
                    _ => {
                        let which = self.midi.inst.more.cut.which % VALUES;
                        (which, (d.from.1 - y) / d.area.3.max(1.))
                    }
                };
                let by = if self.midi.roll.mods.ctrl { by / 5. } else { by };
                let next = z.worth(i as usize)[which] + 2. * by;
                z.set_worth(i as usize, which, (next * 100.).round() / 100.);
                self.midi.inst.more.preview = Some(p);
                self.slice_said();
                return Ok(());
            }
            _ => return Ok(()),
        }
        self.midi.inst.more.preview = Some(p);
        self.say_zone();
        Ok(())
    }
    pub(in crate::studio) fn more_release(&mut self) -> Result<()> {
        let Some(d) = self.midi.inst.more.drag.take() else {
            return Ok(());
        };
        let next = self.midi.inst.more.preview.take();
        if let Some(next) = next.filter(|n| **n != *d.base) {
            let status = std::mem::take(&mut self.status);
            self.midi.inst.last = None;
            return self.patch_edit(&status, |p, _| {
                *p = *next;
                Ok(())
            });
        }
        if let (Part::Zone(_), false) = (d.part, d.moved) {
            self.inst_hear();
        }
        Ok(())
    }
    /// The right button: a cut goes away, and what is left goes back to where
    /// it usually stands.
    pub(in crate::studio) fn more_secondary(&mut self, part: Part) -> Result<()> {
        match part {
            Part::Mark(m @ (Mark::Slice(_) | Mark::LoopStart | Mark::LoopEnd | Mark::Fade)) => {
                self.midi.inst.more.mark = m;
                self.more_key(Key::Unslice)
            }
            Part::Strip(pad, fader @ (Fader::Level | Fader::Pan)) => {
                let k = if fader == Fader::Pan { 8 } else { 7 };
                let at = crate::audio::instruments::pad_place(pad as usize, k);
                self.midi.inst.last = None;
                self.patch_edit("Back to its usual place", |p, _| {
                    p.put(at, p.kind.layout().param(at).default);
                    Ok(())
                })
            }
            Part::Zone(i) => {
                self.midi.inst.zone = i as usize;
                self.inst_hear();
                Ok(())
            }
            Part::Cut(i) | Part::Worth(i, _) => {
                let which = match part {
                    Part::Worth(_, which) => which as usize,
                    _ => self.midi.inst.more.cut.which % VALUES,
                };
                self.slice_press(i as usize, None);
                let zone = self.midi.inst.zone;
                self.zone_change(zone, "Back to zero", |z| {
                    z.set_worth(i as usize, which, 0.);
                    Ok(())
                })
            }
            _ => Ok(()),
        }
    }
    /// The rows of the list of slices that are on show.
    fn slice_rows(&self) -> Option<std::ops::RangeInclusive<usize>> {
        let rows = self.hits.iter().filter_map(|h| match h.action {
            Action::Sampler(Part::Worth(i, _)) => Some(i as usize),
            _ => None,
        });
        let (first, last) = (rows.clone().min()?, rows.max()?);
        Some(first..=last)
    }
    /// Zoom and scroll the waveform. False elsewhere.
    pub(in crate::studio) fn more_wheel(&mut self, x: f32, y: f32, across: f32, up: f32) -> bool {
        let over = self.hit(x, y).map(|h| h.action);
        if let (Some(Action::Sampler(Part::Worth(..))), Some(rows)) = (over, self.slice_rows()) {
            self.slice_scroll(rows, up);
            return true;
        }
        if !matches!(
            over,
            Some(Action::Sampler(Part::Wave | Part::Mark(_) | Part::Whole))
        ) {
            return false;
        }
        let (Ok((_, media)), Some(area)) = (self.zone_now(), self.picture(Part::Wave)) else {
            return true;
        };
        let (from, len) = self.wave_view(media.frames);
        if up != 0. && !self.midi.roll.mods.shift {
            let at = Self::frame_at(area, (from, len), x);
            self.wave_zoom(at, up as f64, media.frames);
            return true;
        }
        let across = if across != 0. { across } else { -up };
        let by = (len as f64 * across as f64 / 12.) as i64;
        let next = (from as i64 + by).clamp(0, (media.frames - len) as i64);
        if len < media.frames {
            self.midi.inst.more.view = (next as u64, len);
        }
        true
    }

    // ------------------------------------------------------------- hearing

    /// Hear what the page is about, and follow it in the picture.
    fn inst_hear(&mut self) {
        self.inst_listen();
        let Some(s) = self.inst() else { return };
        let key = match s.patch.zones.get(s.zone) {
            Some(z) => z.root.clamp(z.low, z.high),
            None => 60,
        };
        self.midi.inst.more.heard = Some((Instant::now(), key));
    }
    fn key_heard(&mut self, key: u8) -> Result<()> {
        self.midi.until = Some(Instant::now() + Duration::from_millis(600));
        let on = std::mem::replace(&mut self.midi.roll.audition, true);
        self.roll_voice(Some(key), 100);
        self.midi.roll.audition &= on;
        self.midi.inst.more.heard = Some((Instant::now(), key));
        self.status = format!("Key {}", key_name(key));
        Ok(())
    }
    /// The picture follows a sound that was started from it.
    pub(in crate::studio) fn more_moves(&self) -> bool {
        let heard = self.midi.inst.more.heard;
        heard.is_some_and(|h| h.0.elapsed() < Duration::from_secs(2))
            && self.inst().is_some_and(|s| s.patch.kind == Kind::Sampler)
    }
    /// Make what the pictures show, if anything in it has changed.
    pub(super) fn more_tick(&mut self) {
        const COLUMNS: usize = 1_024;
        if self.zones_chosen().is_empty() {
            // Zones came or went, and the numbers mean other ones now.
            self.midi.inst.more.chosen = Chosen::default();
        }
        let Some(s) = self.inst() else { return };
        if s.patch.kind == Kind::Drum {
            let l = s.patch.kind.layout();
            let mine = |i: &usize| l.id(*i).starts_with("hit.") || l.id(*i).starts_with("knob.");
            let from: Vec<f32> = (0..l.len()).filter(mine).map(|i| s.patch.at(i)).collect();
            if self.midi.inst.more.hit.0 != from {
                let drawn = crate::audio::instruments::pictures::hit(s.patch, 256);
                self.midi.inst.more.hit = (from, drawn);
            }
            return;
        }
        let Some(z) = s.patch.zones.get(s.zone) else {
            return;
        };
        let Some(media) = s.bank.get(z.sample as usize).cloned() else {
            return;
        };
        let e = &mut self.midi.inst.more;
        if e.of.as_ref() != Some(&media.path) {
            // Another sample starts with all of it on show.
            (e.of, e.view, e.mark) = (Some(media.path.clone()), (0, 0), Mark::Start);
            e.cursor = 0;
        }
        let view = self.wave_view(media.frames);
        let of = (media.path.clone(), view.0, view.1, COLUMNS);
        if self.midi.inst.more.detail.of != of {
            let columns = columns(&media, view, COLUMNS);
            self.midi.inst.more.detail = Detail { of, columns };
        }
    }

    // --------------------------------------------------------------- files

    /// Keep this sampler with its samples in a file of its own.
    pub(super) fn sampler_save(&mut self) -> Result<()> {
        self.sampler_save_in(sounds()?)
    }
    fn sampler_save_in(&mut self, dir: PathBuf) -> Result<()> {
        ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        let (seq, bank) = self.own_sequence()?;
        let patch = seq.patch.context("Control changed")?;
        ensure!(!patch.zones.is_empty(), "Add a sample first");
        let name = patch.name.clone();
        let track = self.now.track;
        self.midi.inst.job = Some(Job {
            worker: std::thread::spawn(move || {
                std::fs::create_dir_all(&dir)?;
                let path = free_file(&dir, &name, multisample::EXTENSION)?;
                multisample::write(&path, &patch, &bank, &Default::default())?;
                Ok(Done::Saved(path))
            }),
            target: Target::Sound,
            track,
            way: self.way(),
        });
        self.status = "Writing the sampler file…".into();
        Ok(())
    }
    /// Write a sampler for other programs, with these words about it.
    pub(in crate::studio) fn sampler_write_open(
        &mut self,
        dir: PathBuf,
        patch: Patch,
        bank: Bank,
        about: Origin,
    ) -> Result<()> {
        ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        self.midi.inst.job = Some(Job {
            worker: std::thread::spawn(move || {
                std::fs::create_dir_all(&dir)?;
                let path = free_file(&dir, &patch.name, multisample::OPEN)?;
                let progress = Default::default();
                let report = multisample::write_open(&path, &patch, &bank, &about, &progress)?;
                Ok(Done::Shared(path, report))
            }),
            target: Target::Sound,
            track: self.now.track,
            way: self.way(),
        });
        self.status = "Writing the sampler file…".into();
        Ok(())
    }
    /// Another preset of the SF2 file that this sampler came from.
    pub(super) fn sampler_program(&mut self, d: i32) -> Result<()> {
        ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        let font = self.midi.inst.more.font.as_mut();
        let (path, all, at) = font.context("Drop an SF2 file here first")?;
        *at = choices::pick(*at, d, all.len(), |i| all[i].name.as_str())?;
        let (path, program) = (path.clone(), *at);
        let track = self.now.track;
        let files = vec![path];
        self.midi.inst.job = Some(Job {
            worker: std::thread::spawn(move || load(&files, Target::Sound, program)),
            target: Target::Sound,
            track,
            way: self.way(),
        });
        self.status = "Loading samples…".into();
        Ok(())
    }
    pub(super) fn program_name(&self) -> String {
        let font = self.midi.inst.more.font.as_ref();
        font.map_or("-".into(), |(_, all, at)| {
            all.get(*at)
                .map_or("-".into(), |p| p.name.chars().take(15).collect())
        })
    }
    /// Take what a file with several samples held.
    pub(super) fn sampler_take(
        &mut self,
        sound: Sound,
        programs: Vec<Program>,
        target: Target,
        file: Option<PathBuf>,
    ) -> Result<()> {
        let Sound {
            patch,
            bank,
            report,
        } = sound;
        let (name, count) = (patch.name.clone(), patch.zones.len());
        let kept = |a: &mut Self, report: Report| {
            a.status = format!("{name}   •   {}", plural(count, "zone"));
            a.exchange_note(name.clone(), report, false);
        };
        if let (Some(file), false) = (file, programs.is_empty()) {
            let known = self.midi.inst.more.font.as_ref();
            let at = known.filter(|f| f.0 == file).map_or(0, |f| f.2);
            self.midi.inst.more.font = Some((file, programs, at));
        }
        if target == Target::Track {
            let mut seq = Sequence::new(self.now.session.bpm_at(self.cursor), 1);
            seq.play_with(patch);
            let name = short_name(&name);
            let t = session::sequence::instrument_track(name, seq, 0, bank)?;
            self.add_track(t)?;
            self.midi.last = None;
            kept(self, report);
            return Ok(());
        }
        self.midi.inst.last = None;
        self.midi.inst.zone = 0;
        self.inst_edit("", |seq, own| {
            let mut patch = patch;
            // Remote pages belong to the track.
            if let Some(old) = seq.patch.as_deref() {
                patch.remotes = old.remotes.clone();
            }
            seq.play_with(patch);
            *own = bank;
            Ok(())
        })?;
        kept(self, report);
        Ok(())
    }
    /// The selected audio clip as a sampler whose keys play its slices.
    pub(in crate::studio) fn slice_to_sampler(&mut self, how: super::clip::Slices) -> Result<()> {
        self.wave_kit_as(how, true)
    }
}
/// Settings of a pad that its strip has, by their place among those of a pad.
const STRIP: [(usize, &str); 5] = [
    (7, "Gain"),
    (8, "Pan"),
    (ACCENT, "Accent"),
    (MUTE, "Mute"),
    (SOLO, "Solo"),
];
/// The lowest and highest level in each of `n` columns over part of a sample.
fn columns(media: &Media, (from, len): (u64, u64), n: usize) -> Vec<(f32, f32)> {
    let at = |i: usize| from + (len as u128 * i as u128 / n as u128) as u64;
    if len > 1 << 19 {
        // Peaks were kept when it was read, and are fine enough for this.
        let peaks = &media.peaks;
        return (0..n)
            .map(|i| {
                let a = at(i) as usize / session::PEAK;
                let b = (at(i + 1) as usize).div_ceil(session::PEAK).max(a + 1);
                let part = peaks.get(a..b.min(peaks.len())).unwrap_or(&[]);
                let top = part.iter().fold(0f32, |x, y| x.max(*y));
                (-top, top)
            })
            .collect();
    }
    let Ok(sound) = media.samples(from, len.min(media.frames - from)) else {
        return vec![(0., 0.); n];
    };
    (0..n)
        .map(|i| {
            let a = (at(i) - from) as usize * 2;
            let b = ((at(i + 1) - from) as usize * 2).max(a + 2);
            let part = sound.get(a..b.min(sound.len())).unwrap_or(&[]);
            let ends = part
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
            if part.is_empty() {
                (0., 0.)
            } else {
                ends
            }
        })
        .collect()
}
fn chance(share: Option<(f32, f32)>) -> String {
    let Some((a, b)) = share else {
        return "Always".into();
    };
    let count = (1. / (b - a)).round();
    let at = (a * count).round() + 1.;
    // Even shares have names. Files can bring any others.
    match ((at - 1.) / count - a).abs() < 1e-3 && (at / count - b).abs() < 1e-3 {
        true => format!("{at:.0} of {count:.0}"),
        false => format!("{:.0} to {:.0}%", a * 100., b * 100.),
    }
}
/// Shares of chance in the order a control steps through them.
fn next_chance(now: Option<(f32, f32)>, d: i32) -> Result<Option<(f32, f32)>> {
    let mut all = vec![None];
    for count in 2..=8 {
        for i in 0..count {
            all.push(Some((
                i as f32 / count as f32,
                (i + 1) as f32 / count as f32,
            )));
        }
    }
    let near = |a: &Option<(f32, f32)>| match (a, now) {
        (None, None) => true,
        (Some(a), Some(b)) => (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1e-3,
        _ => false,
    };
    let at = all.iter().position(near).unwrap_or(0);
    Ok(all[choices::pick(at, d, all.len(), |i| chance(all[i]))?])
}
/// Off, one way round, and back and forth.
pub(super) fn turn_loop(z: &mut Zone, d: i32) -> Result<()> {
    let now = match (z.repeat, z.bounce) {
        (None, _) => 0,
        (Some(_), false) => 1,
        (Some(_), true) => 2,
    };
    let next = choices::pick(now, d, 3, |i| LOOPS[i])?;
    if next == 0 {
        (z.repeat, z.fade, z.bounce) = (None, 0, false);
        return Ok(());
    }
    let len = z.end - z.start;
    z.repeat = z.repeat.or(Some((z.start + len / 2, z.end)));
    z.bounce = next == 2;
    Ok(())
}
/// What ends the notes of a zone.
fn choked(by: u8) -> String {
    match by {
        0 => "Its own".into(),
        UNCHOKED => "Nothing".into(),
        n => n.to_string(),
    }
}
const LOOPS: [&str; 3] = ["Off", "Forward", "Back and forth"];
/// What each control of the page about one zone does, by the numbers that
/// `zone_tool` and `setup` know. Number 22 came later.
const SETUP: [usize; 23] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 22, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
];
/// Controls of the page about one zone.
fn setup(z: &mut Zone, i: usize, d: i32, fine: bool) -> Result<()> {
    let own = |z: &mut Zone| -> Result<()> {
        ensure!(z.own.is_some(), "Turn the zone's own envelope on first");
        Ok(())
    };
    let time = |t: f32, most: f32| {
        // As the times of the sampler step.
        let step = match t {
            t if t < 10. || t == 10. && d < 0 => 1.,
            t if t < 100. || t == 100. && d < 0 => 10.,
            t if t < 1_000. || t == 1_000. && d < 0 => 100.,
            _ => 500.,
        };
        let step = if fine { step / 10. } else { step };
        (((t + step * d as f32) * 10.).round() / 10.).clamp(0., most)
    };
    match i {
        4 => {
            z.way = choices::turn(&Way::ALL, &z.way, d, |w| w.name())?;
        }
        5 => z.turned = !z.turned,
        6 => {
            ensure!(z.repeat.is_some(), "Turn the loop on first");
            z.leave = !z.leave;
        }
        7 => z.late = !z.late,
        9 | 10 => {
            let most = (z.high - z.low) as i32;
            z.fades[i - 9] = shifted(z.fades[i - 9], d, 0, most as u8);
        }
        11 | 12 => {
            let by = if fine { d } else { 4 * d };
            let most = z.loud - z.soft;
            z.fades[i - 9] = shifted(z.fades[i - 9], by, 0, most);
        }
        13 => z.chance = next_chance(z.chance, d)?,
        14 => z.choke = shifted(z.choke, d, 0, CHOKES),
        15 => {
            let now = z.choked_by.into();
            z.choked_by = choices::pick(now, d, UNCHOKED as usize + 1, |i| choked(i as u8))? as u8;
        }
        16 => {
            z.own = match z.own {
                Some(_) => None,
                None => Some(Own::default()),
            }
        }
        17..=21 => {
            own(z)?;
            if let Some(o) = &mut z.own {
                match i {
                    17 => o.attack = time(o.attack, Own::LONGEST),
                    18 => o.hold = time(o.hold, Own::LONGEST),
                    19 => o.decay = time(o.decay, Own::LONGEST),
                    20 => {
                        let by = if fine { 1. } else { 5. };
                        o.sustain = (o.sustain + by * d as f32).round().clamp(0., 100.);
                    }
                    _ => o.release = time(o.release, Own::LONGEST),
                }
            }
        }
        _ => anyhow::bail!("Control changed"),
    }
    Ok(())
}
/// The sounds a pad can have, in the order its control steps through them: the
/// engines first, then the drum voices.
pub(super) fn pad_sounds() -> usize {
    ENGINES.len() + percussion::NAMES.len() - 1
}
pub(super) fn pad_sound(p: &Patch, pad: usize) -> usize {
    match p.pad_model(pad) {
        0 => p.at(crate::audio::instruments::pad_place(pad, 0)) as usize,
        m => ENGINES.len() + m - 1,
    }
}
pub(super) fn pad_sound_name(i: usize) -> &'static str {
    match i.checked_sub(ENGINES.len()) {
        None => ENGINES[i],
        Some(m) => percussion::NAMES.get(m + 1).copied().unwrap_or("-"),
    }
}
/// Give a pad another sound. A drum voice brings its usual knobs.
pub(super) fn put_pad_sound(p: &mut Patch, pad: usize, i: usize) {
    let engine = crate::audio::instruments::pad_place(pad, 0);
    let had = p.pad_model(pad) > 0;
    match i.checked_sub(ENGINES.len()) {
        Some(m) => {
            p.dress(pad, m + 1);
            p.pad_mut(pad).name.clear();
        }
        None => {
            if had {
                p.dress(pad, 0);
                let layout = p.kind.layout();
                for k in 2..7 {
                    let at = crate::audio::instruments::pad_place(pad, k);
                    p.put(at, layout.param(at).default);
                }
                p.pad_mut(pad).name.clear();
            }
            p.put(engine, i as f32);
        }
    }
}

#[cfg(test)]
#[path = "sampler_tests.rs"]
mod tests;
