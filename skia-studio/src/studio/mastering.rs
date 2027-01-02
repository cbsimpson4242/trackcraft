// SPDX-License-Identifier: GPL-3.0-or-later
//! Export settings and loudness analysis, rendered off the UI thread. Ctrl+E
//! and the stem exports use the same settings as this page.
use super::*;
use crate::{
    audio::mastering::{
        analyze,
        parts::{render_parts, Labels},
        ranges::Which, render_stems_as, Codecs, Dither, Format,
        Options, Progress, Quality, Report, Spec, Stems,
    },
    audio::{click, typed},
    bridge::Tool,
};
use std::sync::Arc;

#[path = "mastering/files.rs"]
mod files;
pub(super) use files::Files;

/// Name, LUFS target and true peak ceiling.
const PRESETS: [(&str, i32, i32); 4] = [
    ("Streaming", -14, -1),
    ("Podcast", -16, -1),
    ("Broadcast", -23, -1),
    ("Loud", -9, -1),
];

/// Choices are kept as made. A format that cannot hold one uses the nearest it
/// can, says so, and gives the choice back with the next format.
#[derive(Clone, Copy, PartialEq)]
struct Settings {
    format: Format,
    rate: u32,
    /// It is that of the project, whatever that is.
    follows: bool,
    bits: u16,
    /// For 16 and 24 bits.
    dither: [Dither; 2],
    /// For MP3, Vorbis, Opus and AAC.
    quality: [Quality; 4],
    tail: u32,
    normalize: bool,
    target: i32,
    ceiling: i32,
    /// Unset ends follow the arrangement as it grows or shrinks.
    start: Option<u64>,
    end: Option<u64>,
    which: Which,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            format: Format::Wav,
            rate: RATE,
            follows: true,
            bits: 24,
            dither: [Dither::Tpdf, Dither::Off],
            quality: [
                Quality::Kbps(320),
                Quality::Vbr(6),
                Quality::Kbps(160),
                Quality::Kbps(256),
            ],
            tail: 0,
            normalize: false,
            target: -14,
            ceiling: -1,
            start: None,
            end: None,
            which: Which::Chosen,
        }
    }
}
fn cycle<T: Copy + PartialEq>(list: &[T], now: T, d: i32) -> T {
    let i = list.iter().position(|v| *v == now).unwrap_or(0) as i32;
    list[(i + d).rem_euclid(list.len() as i32) as usize]
}
fn khz(rate: u32) -> String {
    told!("{what} kHz", what = f64::from(rate) / 1000.)
}
impl Settings {
    fn preset(&self) -> Option<usize> {
        PRESETS
            .iter()
            .position(|p| self.normalize && (p.1, p.2) == (self.target, self.ceiling))
    }
    /// The rate the file will have.
    fn rate(&self) -> u32 {
        let rates = self.format.rates();
        if rates.contains(&self.rate) {
            return self.rate;
        }
        // Stay in the 44.1 kHz family where the format allows it.
        let family = |r: u32| r.is_multiple_of(11_025);
        *rates
            .iter()
            .rfind(|r| family(**r) == family(self.rate))
            .unwrap_or(&rates[0])
    }
    fn bits(&self) -> u16 {
        match self.format.depths() {
            all if all.is_empty() || all.contains(&self.bits) => self.bits,
            // The nearest that is left, which is the deepest.
            all => *all.last().unwrap_or(&self.bits),
        }
    }
    /// Position in `dither`, when the file holds integers.
    fn depth(&self) -> Option<usize> {
        match self.bits() {
            _ if self.format.lossy() => None,
            16 => Some(0),
            24 => Some(1),
            _ => None,
        }
    }
    /// Position in `quality` for lossy formats.
    fn lossy(&self) -> Option<usize> {
        [Format::Mp3, Format::Vorbis, Format::Opus, Format::Aac]
            .iter()
            .position(|f| *f == self.format)
    }
    fn spec(&self) -> Spec {
        Spec {
            format: self.format,
            rate: self.rate(),
            bits: self.bits(),
            dither: self.depth().map_or(Dither::Off, |i| self.dither[i]),
            quality: self.quality[self.lossy().unwrap_or(0)],
        }
    }
    /// The file to expect, and any choice this format cannot follow.
    fn describe(&self) -> String {
        let mut text = self.spec().to_string();
        let name = self.format.name();
        if self.rate() != self.rate {
            let only = self.format.rates().iter().map(|r| khz(*r));
            let only: Vec<_> = only.collect();
            text += &told!(
                " • {name} holds {only} only, not {khz}",
                name,
                only = only.join(say(" or ")),
                khz = khz(self.rate)
            );
        }
        if !self.format.lossy() && self.bits() != self.bits {
            text += &match self.format {
                Format::Aifc => told!(" • {name} is 32-bit float only, not {bits}-bit", name, bits = self.bits),
                _ => told!(" • {name} has no {bits}-bit float", name, bits = self.bits),
            };
        }
        text
    }
    /// The requested part of an arrangement of `len` frames.
    fn range(&self, len: u64) -> Result<(u64, u64)> {
        ensure!(len > 0, "Add audio before mastering");
        let start = self.start.unwrap_or(0);
        let end = self.end.unwrap_or(len).min(len);
        ensure!(
            start < end,
            "The range is outside the song. Choose Whole song"
        );
        Ok((start, end))
    }
    /// A tail only makes sense where the song itself stops.
    fn rings_out(&self, len: u64) -> bool {
        self.end.is_none_or(|end| end >= len)
    }
    fn options(&self, len: u64) -> Result<Options> {
        let range = self.range(len)?;
        Ok(Options {
            spec: self.spec(),
            tail: if self.rings_out(len) { self.tail } else { 0 },
            target: self.normalize.then_some(self.target),
            ceiling: self.ceiling,
            range: (range != (0, len)).then_some(range),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Work {
    Master,
    Stems,
    /// One file for each stem type.
    Types,
    Analyze,
    /// The beats of the metronome alone.
    Click,
}
enum Done {
    Report(Report),
    /// Several files of one export.
    Parts(Vec<Report>),
    Stems(Stems),
    Types(typed::Summary),
}
struct Worker {
    handle: JoinHandle<Result<Done>>,
    progress: Arc<Progress>,
    work: Work,
    /// The new file or folder. None while only analyzing.
    path: Option<PathBuf>,
    /// All files, if the export has several parts.
    files: Vec<PathBuf>,
    id: u64,
    settings: Settings,
    range: Option<(u64, u64)>,
    /// The last progress shown, so that newer messages are left alone.
    status: String,
}
struct Measured {
    report: Report,
    id: u64,
    settings: Settings,
    /// The loop and the marked time change without the settings.
    range: Option<(u64, u64)>,
}
#[derive(Default)]
pub(super) struct Editor {
    pub(super) active: bool,
    settings: Settings,
    worker: Option<Worker>,
    last: Option<Measured>,
    /// Whether the encoders were looked up since the page opened.
    looked: bool,
    looking: Option<JoinHandle<Codecs>>,
    codecs: Option<Codecs>,
}
impl Editor {
    /// Why the selected format cannot be written here, once that is known.
    fn missing(&self) -> Option<String> {
        let codecs = self.codecs.as_ref()?;
        let error = codecs.check(self.settings.format).err()?;
        Some(error.to_string())
    }
}

/// Group of the tools for an export by stem type.
const TYPES: &str = "By stem type";

fn clock(frame: u64) -> String {
    clock_at(frame, RATE)
}
fn clock_at(frame: u64, rate: u32) -> String {
    let tenths = frame * 10 / u64::from(rate);
    lang::decimal(format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10))
}
/// Silence has no finite loudness or peak.
fn level(v: f64, unit: &str) -> String {
    if v.is_finite() {
        told!("{v:.1} {unit}", v, unit = known(unit))
    } else {
        say("Silent").into()
    }
}
/// What was written, before the figures: a narrow footer cuts the end off.
fn exported(what: &str, spec: Spec, clipped: u64, name: &str) -> String {
    let over = match clipped {
        0 => String::new(),
        // Floating point and lossy files keep these for a later gain change.
        n if spec.float() => told!(" • {n} samples over 0 dBFS", n),
        n => told!(" • {n} samples clipped", n),
    };
    told!("Exported {what}{spec}{over} • ~/Music/TrackCraft/Skia/{name}", what = known(what), spec, over, name = own(name))
}
fn summary(r: &Report) -> String {
    told!(
        "{level} • {level2} • {range:.1} LU range • {gain:+.1} dB gain • {clipped} clipped • {clock_at}",
        level = level(r.integrated, "LUFS"),
        level2 = level(r.peak, "dBTP"),
        range = r.range,
        gain = r.gain,
        clipped = r.clipped,
        clock_at = clock_at(r.frames, r.rate)
    )
}

impl Studio {
    pub(super) fn mastering_busy(&self) -> bool {
        self.mastering.worker.is_some()
    }
    /// The file format of this page, which other exports use as well.
    pub(super) fn mastering_spec(&self) -> Spec {
        self.mastering_settings().spec()
    }
    /// The settings of the page with the rate that a file would have.
    fn mastering_settings(&self) -> Settings {
        let mut s = self.mastering.settings;
        if s.follows {
            s.rate = self.now.session.chosen.hz();
        }
        s
    }
    /// Whether an export now would measure the same.
    fn mastering_fresh(&self, l: &Measured) -> bool {
        let same = || self.mastering_options().is_ok_and(|o| o.range == l.range);
        l.id == self.now.id && l.settings == self.mastering_settings() && same()
    }
    pub(super) fn mastering_tools(&self) -> Vec<Tool> {
        let m = &self.mastering;
        let s = &self.mastering_settings();
        let len = self.now.session.end();
        let progress = m.worker.as_ref().map(|w| w.progress.to_string());
        let run = |label: &'static str, work: Work, idle: String| {
            let on = m.worker.as_ref().is_some_and(|w| w.work == work);
            let value = progress.clone().filter(|_| on);
            tool("Export", label, value.unwrap_or(idle), on)
        };
        let fresh = m.last.as_ref().is_some_and(|l| self.mastering_fresh(l));
        let results = if m.last.is_some() && !fresh {
            "Results (outdated)"
        } else {
            "Results"
        };
        let result = |label: &'static str, value: fn(&Report) -> String| {
            tool(
                results,
                label,
                m.last
                    .as_ref()
                    .map_or(told!("Analyze"), |l| value(&l.report)),
                fresh,
            )
        };
        // The range counts for stems and the analysis of several parts.
        let here = s.which == Which::Chosen || s.which.several();
        let whole = here && s.start.is_none() && s.end.is_none();
        let rings_out = self.export_rings_out();
        let name = s.format.name();
        vec![
            run("Export master", Work::Master, keymap::with_ctrl('E')),
            run("Export stems", Work::Stems, say("New folder").into()),
            run("Analyze only", Work::Analyze, say("No file").into()),
            tool(
                "Export",
                "Cancel",
                if progress.is_some() { "Stop" } else { "Idle" },
                false,
            ),
            tool(
                "Format",
                "Format",
                if m.missing().is_some() {
                    told!("{name}, no encoder", name)
                } else {
                    name.into()
                },
                false,
            ),
            tool(
                "Format",
                "Sample rate",
                if s.format.rates().len() == 1 {
                    told!("{khz} only", khz = khz(s.rate()))
                } else {
                    khz(s.rate())
                },
                false,
            ),
            match s.lossy() {
                Some(i) => tool(
                    "Format",
                    "Quality",
                    s.format.quality_name(s.quality[i]),
                    false,
                ),
                None => tool("Format", "Bit depth", s.spec().depth_name(), false),
            },
            tool(
                "Format",
                "Dither",
                s.depth().map_or("Not needed", |i| s.dither[i].name()),
                s.depth().is_some_and(|i| s.dither[i] != Dither::Off),
            ),
            tool(
                "Loudness",
                "Normalize",
                if s.normalize { "On" } else { "Off" },
                s.normalize,
            ),
            tool(
                "Loudness",
                "Preset",
                match s.preset() {
                    Some(i) => PRESETS[i].0,
                    None if s.normalize => "Custom",
                    None => "Off",
                },
                s.preset().is_some(),
            ),
            tool(
                "Loudness",
                "Target",
                told!("{target} LUFS", target = s.target),
                s.normalize,
            ),
            tool(
                "Loudness",
                "Peak ceiling",
                told!("{ceiling} dBTP", ceiling = s.ceiling),
                s.normalize,
            ),
            tool(
                "Range",
                "Start at cursor",
                clock(s.start.unwrap_or(0)),
                here && s.start.is_some(),
            ),
            tool(
                "Range",
                "End at cursor",
                clock(s.end.unwrap_or(len).min(len)),
                here && s.end.is_some(),
            ),
            tool("Range", "Selected clip", "Use", false),
            tool(
                "Range",
                "Whole song",
                if whole { "On" } else { "Reset" },
                whole,
            ),
            tool(
                "Range",
                "Effect tail",
                if rings_out {
                    told!("{tail} s", tail = s.tail)
                } else {
                    say("Song end only").into()
                },
                s.tail > 0 && rings_out,
            ),
            result("Integrated", |r| level(r.integrated, "LUFS")),
            result("True peak", |r| level(r.peak, "dBTP")),
            result("Loudness range", |r| told!("{range:.1} LU", range = r.range)),
            result("Gain / clipped", |r| {
                told!("{gain:+.1} dB / {clipped}", gain = r.gain, clipped = r.clipped)
            }),
            {
                let on = m.worker.as_ref().is_some_and(|w| w.work == Work::Types);
                let value = progress.clone().filter(|_| on);
                let idle = match typed::files(&self.now.session).len() {
                    1 => say("1 file").into(),
                    n => told!("{n} files", n),
                };
                tool(TYPES, "One file per type", value.unwrap_or(idle), on)
            },
            match typed::uneven(&self.now.session).first() {
                None => tool(TYPES, "Adds up to the mix", "Yes", true),
                Some(_) => tool(TYPES, "Adds up to the mix", "Not exactly", false),
            },
        ]
        .into_iter()
        .chain(self.export_tools())
        .collect()
    }
    pub(super) fn mastering_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let len = self.now.session.end();
        let at = self.cursor;
        match k {
            0 => return self.mastering_start(Work::Master),
            1 => return self.mastering_start(Work::Stems),
            2 => return self.mastering_start(Work::Analyze),
            3 => {
                let w = self
                    .mastering
                    .worker
                    .as_ref()
                    .context("No export is running")?;
                w.progress.cancel();
                self.status = say("Cancelling…").into();
                return Ok(());
            }
            17..=20 => {
                let l = self
                    .mastering
                    .last
                    .as_ref()
                    .context("Choose Analyze only or Export master first")?;
                let old = !self.mastering_fresh(l);
                self.status = said!(
                    "{what}{summary}",
                    what = if old { "Outdated • " } else { "" },
                    summary = summary(&l.report)
                );
                return Ok(());
            }
            21 => return self.mastering_start(Work::Types),
            22 => {
                self.status = self.types_told().into();
                return Ok(());
            }
            23.. => return self.export_tool(k - 23, d),
            _ => {}
        }
        let rings_out = self.export_rings_out();
        // Edit a copy so a refused change leaves the settings alone.
        let mut s = self.mastering_settings();
        let own = self.now.session.chosen.hz();
        let name = s.format.name();
        match k {
            4 => s.format = cycle(&Format::ALL, s.format, d),
            5 => {
                let rates = s.format.rates();
                ensure!(
                    rates.len() > 1,
                    "{name} runs at {khz} only. Other formats offer more rates",
                    name,
                    khz = khz(rates[0])
                );
                s.rate = cycle(rates, s.rate(), d);
                s.follows = s.rate == own;
            }
            6 => match s.lossy() {
                Some(i) => s.quality[i] = cycle(s.format.qualities(), s.quality[i], d),
                None => s.bits = cycle(s.format.depths(), s.bits(), d),
            },
            7 => {
                let i = s
                    .depth()
                    .context("Dither is for 16-bit and 24-bit WAV, FLAC, AIFF or ALAC")?;
                s.dither[i] = cycle(&Dither::ALL, s.dither[i], d);
            }
            8 => s.normalize = !s.normalize,
            9 => {
                let n = PRESETS.len() as i32;
                let i = match s.preset() {
                    Some(i) => (i as i32 + d).rem_euclid(n),
                    None if d < 0 => n - 1,
                    None => 0,
                };
                (_, s.target, s.ceiling) = PRESETS[i as usize];
                s.normalize = true;
            }
            10 | 11 => {
                ensure!(s.normalize, "Turn on Normalize first");
                if k == 10 {
                    s.target = (s.target + d).clamp(-36, -6);
                } else {
                    s.ceiling = (s.ceiling + d).clamp(-12, 0);
                }
            }
            12 => {
                ensure!(at < len, "Move the cursor before the song end");
                s.start = (at > 0).then_some(at);
                // Moving past the old end starts a new range.
                s.end = s.end.filter(|end| *end > at);
            }
            13 => {
                ensure!(
                    at > s.start.unwrap_or(0),
                    "Move the cursor after the range start"
                );
                s.end = (at < len).then_some(at);
            }
            14 => {
                let c = self
                    .now
                    .session
                    .tracks
                    .get(self.now.track)
                    .and_then(|t| t.lane.clips.get(self.now.clip))
                    .context("Select a clip")?;
                s.start = (c.start > 0).then_some(c.start);
                s.end = (c.end() < len).then_some(c.end());
            }
            15 => {
                s.start = None;
                s.end = None;
            }
            16 => {
                ensure!(
                    rings_out,
                    "The tail needs a range that reaches the song end"
                );
                s.tail = (s.tail as i32 + d).clamp(0, 30) as u32;
            }
            _ => bail!("Unknown mastering control"),
        }
        if matches!(k, 12..=15) {
            // Choosing a range here is choosing to export it.
            s.which = Which::Chosen;
            let (start, end) = s.range(len)?;
            self.status = said!("Master range {clock} to {clock2}", clock = clock(start), clock2 = clock(end));
        }
        self.mastering.settings = s;
        if matches!(k, 4..=7) {
            self.status = match self.mastering.missing() {
                Some(why) => why.into(),
                None if s.rate() == own => s.describe().into(),
                None => said!("{describe} • converted from {own}", describe = s.describe(), own = khz(own)),
            };
        }
        Ok(())
    }
    /// Whether the files of all stem types will add up to the mix, and if not,
    /// why.
    fn types_told(&self) -> String {
        let files = typed::files(&self.now.session).join(", ");
        match typed::uneven(&self.now.session).as_slice() {
            [] => told!("Files: {files}   •   Together they are the mix", files),
            [(bus, device), more @ ..] => {
                let more = match more.len() {
                    0 => String::new(),
                    n => told!(", and {n} more like it", n),
                };
                told!(
                    "Not exactly the mix: {device} on {bus} works on each type alone{more}   •   Switch it off if that matters",
                    device,
                    bus,
                    more)
            }
        }
    }
    pub(super) fn mastering_range_refusal(&self) -> Option<&'static str> {
        let range = self.mastering.settings.range(self.now.session.end());
        let why = "The range of the Export page is outside the song. Choose Whole song";
        range.is_err().then_some(why)
    }
    /// Seconds that an export goes on behind the end.
    pub(super) fn mastering_tail(&self) -> Result<u32> {
        let page = self.mastering_options().map(|o| o.tail);
        let s = &self.mastering.settings;
        match s.which.several() {
            // The last part ends with the song, whatever the page has.
            true => Ok(page.unwrap_or(0).max(s.tail)),
            false => page,
        }
    }
    pub(super) fn mastering_start(&mut self, work: Work) -> Result<()> {
        if self.stretch_first(move |a| a.mastering_start(work))? {
            return Ok(());
        }
        ensure!(
            !self.mastering_busy(),
            "An export is running. Ctrl+Shift+E can cancel it"
        );
        ensure!(!self.busy(), "Wait for the current file to finish");
        self.hosted_flush();
        let paths = self.export_targets(work)?;
        self.mastering_launch(work, paths)
    }
    fn mastering_launch(&mut self, work: Work, paths: Vec<PathBuf>) -> Result<()> {
        let settings = self.mastering_settings();
        let mut options = match work {
            // Each part has a range and a tail of its own.
            Work::Master => Settings {
                start: None,
                end: None,
                ..settings
            }
            .options(self.now.session.end())?,
            _ => self.mastering_options()?,
        };
        let path = paths.first().context("There is nothing to export")?.clone();
        let files = match work {
            Work::Analyze => vec![],
            _ => paths.clone(),
        };
        let parts = match work {
            Work::Master => self.export_parts_to(paths)?,
            _ => vec![],
        };
        if let Some(tail) = parts.iter().map(|p| p.tail).max() {
            options.tail = tail;
        }
        let range = self.mastering_options().ok().and_then(|o| o.range);
        let labels = match work {
            Work::Stems => self.stem_labels()?,
            // They are called by their types, whatever tracks are called.
            Work::Types => Labels {
                tags: self.stem_tags()?,
                ..Labels::default()
            },
            _ => Default::default(),
        };
        // The beats have no hardware in them.
        let print = match work {
            Work::Click => None,
            _ => self.printed()?,
        };
        ensure!(
            print.is_none() || options.tail <= self.printed_tail(),
            "The hardware was not heard for so long behind the end   •   {key_text} plays the song again",
            key_text = self.key_text("file.export-live")
        );
        let session = self.now.session.clone();
        let style = self.phones.style;
        let progress = Arc::new(Progress::default());
        let (out, shared) = (path.clone(), progress.clone());
        let export = move || {
            Ok(match work {
                Work::Master => {
                    let mut all = render_parts(&session, &parts, options, &shared)?;
                    match all.len() {
                        1 => Done::Report(all.remove(0)),
                        _ => Done::Parts(all),
                    }
                }
                Work::Stems => {
                    let made = render_stems_as(&session, &out, options, &labels, &shared)?;
                    Done::Stems(made)
                }
                Work::Types => {
                    let made = typed::render_as(&session, &out, options, &labels, &shared)?;
                    Done::Types(made)
                }
                Work::Analyze => {
                    let scratch = out.parent().unwrap_or(Path::new("."));
                    Done::Report(analyze(&session, scratch, options, &shared)?)
                }
                Work::Click => {
                    let part = options.range.unwrap_or((0, session.end()));
                    let spec = options.spec;
                    Done::Report(click::render(&session, &out, spec, part, style, &shared)?)
                }
            })
        };
        let handle = std::thread::spawn(move || audio::io::bay::printed(print, export));
        self.mastering.worker = Some(Worker {
            handle,
            progress,
            work,
            path: (work != Work::Analyze).then_some(path),
            files,
            id: self.now.id,
            settings,
            range,
            status: String::new(),
        });
        self.status = String::new().into();
        self.mastering_progress();
        Ok(())
    }
    /// Keep the footer current from any page, unless it says something else.
    fn mastering_progress(&mut self) {
        let Some(w) = &mut self.mastering.worker else {
            return;
        };
        if self.status == w.status {
            w.status = told!(
                "{what} {spec} • {progress}",
                what = match w.work {
                    Work::Master => "Master",
                    Work::Stems => "Stems",
                    Work::Types => "Stem types",
                    Work::Analyze => "Analysis",
                    Work::Click => "Click track",
                },
                spec = w.settings.spec(),
                progress = w.progress
            );
            self.status = w.status.clone().into();
        }
    }
    /// Find the encoders once each time the page opens, away from the UI.
    fn mastering_look(&mut self) {
        let m = &mut self.mastering;
        if !m.active {
            m.looked = false;
        } else if !m.looked && m.looking.is_none() {
            m.looked = true;
            m.looking = Some(std::thread::spawn(Codecs::find));
        }
        if let Some(found) = m.looking.take_if(|l| l.is_finished()) {
            m.codecs = found.join().ok();
            if m.active {
                if let Some(why) = m.missing() {
                    self.status = why.into();
                }
            }
        }
    }
    pub(super) fn mastering_tick(&mut self) -> Result<()> {
        self.mastering_look();
        self.mastering_progress();
        let Some(w) = self.mastering.worker.take_if(|w| w.handle.is_finished()) else {
            return Ok(());
        };
        let done = w
            .handle
            .join()
            .unwrap_or_else(|_| Err(anyhow!("Mastering worker stopped")));
        if done.is_err() && w.progress.cancelled() {
            self.status = say("Cancelled. No file was written").into();
            return Ok(());
        }
        let done = done.context(match w.work {
            Work::Master => "Export failed",
            Work::Stems | Work::Types => "Stem export failed",
            Work::Analyze => "Analysis failed",
            Work::Click => "Click track failed",
        })?;
        self.out_made(w.files);
        let name = w.path.as_ref().and_then(|p| p.file_name());
        let name = name.unwrap_or_default().to_string_lossy();
        let spec = w.settings.spec();
        self.status = match &done {
            Done::Report(r) if w.work == Work::Analyze => said!("Analyzed • {summary}", summary = summary(r)),
            Done::Report(r) if w.work == Work::Click => exported("click track • ", spec, r.clipped, &name).into(),
            Done::Report(r) => {
                said!("{exported} • {summary}", exported = exported("", spec, r.clipped, &name), summary = summary(r))
            }
            Done::Parts(all) => {
                let clipped = all.iter().map(|r| r.clipped).sum();
                let loudest = all.iter().map(|r| r.integrated).fold(f64::MIN, f64::max);
                said!(
                    "{what} and {all} more • Loudest {level}",
                    what = exported(&told!("{all} files • ", all = all.len()), spec, clipped, &name),
                    all = all.len() - 1,
                    level = level(loudest, "LUFS")
                )
            }
            Done::Stems(s) => said!(
                "{exported} • {clock_at} • Loudest {loudest} at {level}{what}",
                exported = exported(&told!("{files} stems • ", files = s.files), spec, s.clipped, &name),
                clock_at = clock_at(s.frames, s.rate),
                loudest = s.loudest,
                level = level(s.peak, "dBTP"),
                what = if w.settings.normalize {
                    " • Normalize applies to the master only"
                } else {
                    ""
                }
            ),
            Done::Types(s) => said!(
                "{what}{exported} • {clock_at}",
                what = match s.adds_up() {
                    true => say("The files add up to the mix • ").to_string(),
                    false => told!(
                        "The files are up to {apart:.0} dBFS away from the mix, as effects on shared buses treat each type alone • ",
                        apart = s.apart
                    ),
                },
                exported = exported(&told!("{files} stem types • ", files = s.files), spec, s.clipped, &name),
                clock_at = clock_at(s.frames, s.rate),
            ),
        };
        // The beats say nothing about the song.
        if w.work == Work::Click {
            return Ok(());
        }
        if let Done::Report(report) = done {
            self.mastering.last = Some(Measured {
                report,
                id: w.id,
                settings: w.settings,
                range: w.range,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mastering::RATES;

    fn finish(a: &mut Studio) -> Result<()> {
        let began = Instant::now();
        while a.mastering_busy() {
            assert!(began.elapsed().as_secs() < 60, "The export did not finish");
            std::thread::sleep(std::time::Duration::from_millis(5));
            a.mastering_tick()?;
        }
        Ok(())
    }

    #[test]
    fn settings_stay_in_range_and_follow_the_song() -> Result<()> {
        let mut a = Studio::new(None)?;
        let len = a.now.session.end();
        let tools = a.mastering_tools();
        assert_eq!(tools.len(), 26);
        let groups = tools.chunk_by(|a, b| a.group == b.group);
        let sizes: Vec<_> = groups.map(<[Tool]>::len).collect();
        assert_eq!(sizes, [4, 4, 4, 5, 4, 2, 3]);
        let o = a.mastering.settings.options(len)?;
        assert_eq!((o.spec.format, o.spec.bits), (Format::Wav, 24));
        assert_eq!((o.spec.rate, o.spec.dither), (48_000, Dither::Off));
        assert_eq!((o.tail, o.target, o.range), (0, None, None));
        assert!(a.mastering_tool(10, 1).is_err() && a.mastering_tool(26, 1).is_err());

        a.mastering_tool(6, 1)?;
        a.mastering_tool(16, 99)?;
        a.mastering_tool(9, 1)?;
        a.mastering_tool(10, 99)?;
        a.mastering_tool(11, -99)?;
        let o = a.mastering.settings.options(len)?;
        assert_eq!(
            (o.spec.bits, o.tail, o.target, o.ceiling),
            (32, 30, Some(-6), -12)
        );

        a.cursor = 48000;
        a.mastering_tool(12, 1)?;
        assert!(a.mastering_tool(13, 1).is_err());
        let o = a.mastering.settings.options(len)?;
        assert_eq!((o.tail, o.range), (30, Some((48000, len))));
        a.cursor = 96000;
        a.mastering_tool(13, 1)?;
        let o = a.mastering.settings.options(len)?;
        assert_eq!((o.tail, o.range), (0, Some((48000, 96000))));
        assert!(a.mastering_tool(16, 1).is_err());
        // The song shrank to the range end, then below its start.
        assert_eq!(a.mastering.settings.options(96000)?.tail, 30);
        assert!(a.mastering.settings.options(48000).is_err());
        a.mastering_tool(15, 1)?;
        assert!(a.mastering.settings.options(len)?.range.is_none());
        a.now.session.tracks.clear();
        for k in 0..3 {
            assert!(a.mastering_tool(k, 1).is_err() && !a.mastering_busy());
        }
        Ok(())
    }

    #[test]
    fn formats_explain_their_limits_and_give_choices_back() -> Result<()> {
        let mut a = Studio::new(None)?;
        let value = |a: &Studio, k: usize| a.mastering_tools()[k].value.clone();
        // Up and down through every rate.
        for want in ["88.2 kHz", "96 kHz", "176.4 kHz"] {
            a.mastering_tool(5, 1)?;
            assert_eq!(value(&a, 5), want);
        }
        a.mastering_tool(6, 1)?;
        a.mastering_tool(4, 1)?;
        assert_eq!(
            (value(&a, 4), value(&a, 6)),
            ("FLAC".into(), "24-bit".into())
        );
        assert!(a.status.contains("no 32-bit float"), "{}", a.status);
        a.mastering_tool(4, 1)?;
        // The same family of rates, said out loud.
        assert_eq!(
            (value(&a, 4), value(&a, 5)),
            ("MP3".into(), "44.1 kHz".into())
        );
        assert!(a.status.contains("44.1 kHz or 48 kHz only, not 176.4 kHz"));
        assert_eq!(
            (value(&a, 6), value(&a, 7)),
            ("320 kbps".into(), "Not needed".into())
        );
        a.mastering_tool(6, -1)?;
        assert!(a.mastering_tool(7, 1).is_err());
        a.mastering_tool(4, 2)?;
        assert_eq!(
            (value(&a, 4), value(&a, 5)),
            ("Opus".into(), "48 kHz only".into())
        );
        assert!(a.status.contains("Opus holds 48 kHz only"));
        let error = a.mastering_tool(5, 1).unwrap_err().to_string();
        assert!(error.contains("48 kHz only"), "{error}");
        // AIFF holds whole numbers of every size, and AIFF-C the others.
        a.mastering_tool(4, 1)?;
        assert_eq!(
            (value(&a, 4), value(&a, 6)),
            ("AIFF".into(), "32-bit".into())
        );
        a.mastering_tool(4, 1)?;
        assert_eq!(
            (value(&a, 4), value(&a, 6)),
            ("AIFF-C".into(), "32-bit float".into())
        );
        // Two that another program writes. Only the second keeps every sample.
        a.mastering_tool(4, 1)?;
        assert_eq!(
            (value(&a, 4), value(&a, 5), value(&a, 6), value(&a, 7)),
            (
                "AAC".into(),
                "88.2 kHz".into(),
                "256 kbps".into(),
                "Not needed".into()
            )
        );
        assert!(a.status.contains("96 kHz only, not 176.4 kHz"));
        a.mastering_tool(6, 1)?;
        assert_eq!(value(&a, 6), "320 kbps");
        assert!(a.mastering_tool(7, 1).is_err());
        a.mastering_tool(4, 1)?;
        assert_eq!(
            (value(&a, 4), value(&a, 6)),
            ("ALAC".into(), "24-bit".into())
        );
        assert!(a.status.contains("no 32-bit float"), "{}", a.status);
        // Nothing was lost on the way round.
        a.mastering_tool(4, 1)?;
        assert_eq!(value(&a, 5), "176.4 kHz");
        assert_eq!(
            (value(&a, 6), value(&a, 7)),
            ("32-bit float".into(), "Not needed".into())
        );
        a.mastering_tool(6, 1)?;
        assert_eq!(
            (value(&a, 6), value(&a, 7)),
            ("16-bit".into(), "TPDF".into())
        );
        a.mastering_tool(7, 1)?;
        a.mastering_tool(6, 1)?;
        assert_eq!(
            (value(&a, 6), value(&a, 7)),
            ("24-bit".into(), "Off".into())
        );
        a.mastering_tool(6, -1)?;
        assert_eq!(value(&a, 7), "TPDF shaped");
        a.mastering_tool(4, 2)?;
        assert_eq!(value(&a, 6), "256 kbps");
        // Every reachable combination is one the renderer accepts.
        for _ in 0..Format::ALL.len() {
            a.mastering_tool(4, 1)?;
            for _ in 0..RATES.len() {
                let _ = a.mastering_tool(5, -1);
                for _ in 0..6 {
                    a.mastering_tool(6, 1)?;
                    a.mastering.settings.spec().check()?;
                }
            }
        }
        Ok(())
    }

    #[test]
    fn missing_encoders_show_on_the_page() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.mastering.active = true;
        a.mastering_tick()?;
        let began = Instant::now();
        while a.mastering.codecs.is_none() {
            assert!(began.elapsed().as_secs() < 30);
            std::thread::sleep(std::time::Duration::from_millis(5));
            a.mastering_tick()?;
        }
        // Looked up once, and again when the page is next opened.
        a.mastering_tick()?;
        assert!(a.mastering.looking.is_none());
        a.mastering.active = false;
        a.mastering_tick()?;
        assert!(!a.mastering.looked);
        a.mastering.codecs = Some(Codecs::unavailable());
        a.mastering_tool(4, 2)?;
        assert_eq!(a.mastering_tools()[4].value, "MP3, no encoder");
        assert!(a.status.contains("needs FFmpeg"), "{}", a.status);
        a.mastering_tool(4, -1)?;
        assert_eq!(a.mastering_tools()[4].value, "FLAC");
        Ok(())
    }

    #[test]
    fn exports_run_in_background_with_the_page_settings() -> Result<()> {
        let mut a = Studio::new(None)?;
        let dir = tempfile::tempdir()?;
        a.cursor = 96_000;
        a.mastering_tool(13, 1)?;
        a.mastering_tool(5, -1)?;
        a.mastering_tool(4, 1)?;
        a.mastering_tool(9, 1)?;
        let file = dir.path().join("a.flac");
        a.mastering_launch(Work::Master, vec![file.clone()])?;
        assert!(a.status.starts_with("Master FLAC 24-bit 44.1 kHz"));
        finish(&mut a)?;
        assert!(a.status.starts_with("Exported") && a.status.contains("0:02.0"));
        assert!(std::fs::read(&file)?.starts_with(b"fLaC"));
        assert_eq!(a.mastering.last.as_ref().unwrap().report.frames, 88_200);
        let folder = dir.path().join("a.stems");
        a.mastering_launch(Work::Stems, vec![folder.clone()])?;
        // A message from elsewhere is not overwritten by progress.
        a.status = "Something else".into();
        a.mastering_progress();
        assert_eq!(a.status, "Something else");
        finish(&mut a)?;
        assert!(a.status.contains("6 stems") && a.status.contains("master only"));
        assert_eq!(std::fs::read_dir(folder)?.count(), 6);
        Ok(())
    }
    #[test]
    fn files_of_stem_types_say_whether_they_add_up() -> Result<()> {
        use audio::sound::{Kind, Module};
        use session::{folders::Row, stemtypes::Type};
        let mut a = Studio::new(None)?;
        let dir = tempfile::tempdir()?;
        let value = |a: &Studio, k: usize| a.mastering_tools()[k].value.clone();
        assert_eq!((value(&a, 21), value(&a, 22)), ("1 file".into(), "Yes".into()));
        for (i, of) in [Type::Melody, Type::Drums, Type::Bass].into_iter().enumerate() {
            a.now.session.set_type(Row::Track(i), Some(of));
        }
        assert_eq!((value(&a, 21), value(&a, 22)), ("4 files".into(), "Yes".into()));
        a.mastering_tool(22, 1)?;
        assert!(a.status.starts_with("Files: Drums, Bass, Melody, Without a type"), "{}", a.status);
        let folder = dir.path().join("a.types");
        a.mastering_launch(Work::Types, vec![folder.clone()])?;
        finish(&mut a)?;
        assert!(a.status.starts_with("The files add up to the mix"), "{}", a.status);
        assert!(a.status.contains("4 stem types"));
        assert_eq!(std::fs::read_dir(folder)?.count(), 4);
        // A limiter on the whole mix is named before, and measured behind.
        let main = a.now.session.routing.whole_mix()?;
        let at = a.now.session.routing.index(main).unwrap();
        let b = &mut a.now.session.routing.buses[at];
        (b.name, b.effects.enabled) = ("Whole".into(), true);
        for (kind, up) in [(Kind::Gain, true), (Kind::Limiter, false)] {
            let mut m = Module::new(kind);
            if up {
                m.params[0] = kind.specs()[0].max;
            }
            b.effects.insert(None, m)?;
        }
        assert_eq!(value(&a, 22), "Not exactly");
        a.mastering_tool(22, 1)?;
        let why = "Not exactly the mix: Limiter on Whole works on each type alone";
        assert!(a.status.starts_with(why), "{}", a.status);
        a.mastering_launch(Work::Types, vec![dir.path().join("b.types")])?;
        finish(&mut a)?;
        assert!(a.status.contains("dBFS away from the mix"), "{}", a.status);
        Ok(())
    }

    #[test]
    fn a_running_export_reports_progress_and_can_be_cancelled() -> Result<()> {
        audio::pace::undisturbed(std::time::Duration::from_millis(100), cancelled)
    }
    fn cancelled() -> Result<()> {
        let mut a = Studio::new(None)?;
        let dir = tempfile::tempdir()?;
        assert!(a.mastering_tool(3, 1).is_err());
        let clip = a.now.session.tracks[0].lane.clips[0].clone();
        for i in 1..400 {
            let mut c = clip.clone();
            c.start += c.len * i;
            a.now.session.tracks[0].lane.clips.push(c);
        }
        a.mastering_launch(Work::Master, vec![dir.path().join("long.wav")])?;
        let tools = a.mastering_tools();
        assert!(tools[0].active && tools[0].value.ends_with('%'));
        assert_eq!(
            (tools[2].value.as_str(), tools[3].value.as_str()),
            ("No file", "Stop")
        );
        for k in 0..3 {
            assert!(a.mastering_tool(k, 1).is_err());
        }
        assert!(a.action(Export).is_err());
        a.mastering_tool(3, 1)?;
        let asked = Instant::now();
        finish(&mut a)?;
        let took = asked.elapsed();
        ensure!(took.as_secs() < 5, "it went on for {took:?}");
        assert!(a.status.starts_with("Cancelled"), "{}", a.status);
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        assert!(a.mastering.last.is_none());
        Ok(())
    }

    #[test]
    fn the_footer_says_what_was_written_and_what_clipped() -> Result<()> {
        let mut a = Studio::new(None)?;
        let dir = tempfile::tempdir()?;
        a.cursor = 48_000;
        a.mastering_tool(13, 1)?;
        a.mastering_launch(Work::Master, vec![dir.path().join("clean.wav")])?;
        finish(&mut a)?;
        let start = "Exported WAV 24-bit 48 kHz • ";
        let folder = "~/Music/TrackCraft/Skia/";
        let want = format!("{start}{folder}clean.wav • ");
        assert!(a.status.starts_with(&want), "{}", a.status);
        a.now.session.master = 8.;
        for (work, name) in [(Work::Master, "hot.wav"), (Work::Stems, "hot.stems")] {
            a.mastering_launch(work, vec![dir.path().join(name)])?;
            finish(&mut a)?;
            let clipped = " samples clipped • ";
            let at = a
                .status
                .find(clipped)
                .context("Clipping was not reported")?;
            assert!(a.status[..at].contains("WAV 24-bit 48 kHz • "));
            assert!(a.status[at + clipped.len()..].starts_with(folder));
        }
        // Floating point keeps what is over.
        a.mastering_tool(6, 1)?;
        a.mastering_launch(Work::Master, vec![dir.path().join("float.wav")])?;
        finish(&mut a)?;
        assert!(a.status.contains("32-bit 48 kHz") && a.status.contains("over 0 dBFS"));
        Ok(())
    }

    #[test]
    fn the_session_page_exports_with_the_same_settings() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.action(Tab(crate::bridge::Tab::Tools(0)))?;
        a.refresh_tools(900.);
        let tools = &a.panel.tools;
        let k = tools.iter().position(|t| t.value == "Ctrl E").unwrap();
        assert_eq!(tools[k].label, "Export master");
        // A range that only these settings know about stops it.
        a.mastering.settings.start = Some(a.now.session.end());
        let e = a.action(Tool(k)).unwrap_err().to_string();
        assert!(e.contains("Choose Whole song"), "{e}");
        assert!(!a.busy());
        Ok(())
    }

    #[test]
    fn analysis_runs_in_background_and_goes_stale() -> Result<()> {
        let mut a = Studio::new(None)?;
        let dir = tempfile::tempdir()?;
        a.cursor = 96000;
        a.mastering_tool(13, 1)?;
        assert!(a.mastering_tool(17, 1).is_err());
        a.mastering_launch(Work::Analyze, vec![dir.path().join("unused.wav")])?;
        assert!(a.mastering_busy() && a.mastering_tool(2, 1).is_err());
        finish(&mut a)?;
        assert!(a.status.starts_with("Analyzed"));
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        assert_eq!(a.mastering.last.as_ref().unwrap().report.frames, 96000);
        assert!(a.mastering_tools()[17].active);
        a.mastering_tool(8, 1)?;
        assert!(!a.mastering_tools()[17].active);
        a.mastering_tool(17, 1)?;
        assert!(a.status.starts_with("Outdated"));
        Ok(())
    }
}
