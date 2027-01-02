// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects and media from and for other programs.
//!
//! Every format is read into a `song::Song`, which is then built into a
//! project. What could not be carried over goes into a `Report` instead of
//! stopping the import. Files come from elsewhere: sizes are limited, nothing
//! a project names is run, and no path leads out of the archive or the folder
//! that the user chose.
use super::{stretch::Progress, *};
use std::fmt;

mod als;
mod dawproject;
mod export;
mod folder;
mod inflate;
pub mod multisample;
pub mod outgoing;
pub(crate) mod rack;
mod smf;
mod song;
mod xml;
mod zip;

pub use self::{
    dawproject::write as write_dawproject,
    export::{write_clips, write_note_clips, write_parts, write_track_midi},
    folder::write as write_folder,
    smf::{read_as as read_midi_as, write as write_midi, Split, Tempos},
};
#[cfg(test)]
pub use smf::read as read_midi;

/// Colours of the clip launcher, which clips and scenes may choose from.
pub(super) const PALETTE: [u32; 12] = [
    0xE08A4A, 0xD9B84C, 0x93AD4C, 0x4FAE6A, 0x3FAE9E, 0x4BA8D0, 0x6595DE, 0x7F7FE0, 0xA583DB,
    0xD16F98, 0xD9695F, 0xA8A8AE,
];
/// Colours of tracks, in order.
const TRACKS: [u32; 6] = [0xE08A4A, 0x3FAE9E, 0x6595DE, 0xA583DB, 0xD16F98, 0x93AD4C];

/// The launcher's closest colour, counted from one.
pub(super) fn nearest(rgb: u32) -> u8 {
    closest(PALETTE.into_iter(), rgb)
}
/// The position of the closest colour, counted from one.
fn closest(all: impl Iterator<Item = u32>, rgb: u32) -> u8 {
    let part = |c: u32, i: u32| (c >> (8 * i) & 255) as i32;
    let far = |c: u32| {
        (0..3)
            .map(|i| (part(c, i) - part(rgb, i)).pow(2))
            .sum::<i32>()
    };
    let best = all.zip(1..).min_by_key(|c| far(c.0));
    best.map_or(0, |c| c.1)
}

/// The colour of a track or folder: the one it chose, or that of its position.
pub fn hue_rgb(choice: u32, place: usize) -> u32 {
    if let Some(rgb) = colors::rgb(choice) {
        return rgb;
    }
    let own = choice as usize;
    match own.checked_sub(PALETTE.len() + 1) {
        _ if own == 0 => TRACKS[place % TRACKS.len()],
        None => PALETTE[own - 1],
        Some(i) => TRACKS[i % TRACKS.len()],
    }
}
/// What a clip or scene chooses to have the colour that a file states.
pub(super) fn clip_hue(rgb: u32) -> u32 {
    colors::stated(rgb, launcher::MAX_COLOR)
}
/// The same for a track or folder.
pub fn track_hue(rgb: u32) -> u32 {
    colors::stated(rgb, folders::MAX_HUE)
}

/// Largest text of a project, unpacked.
const MAX_TEXT: u64 = 256 << 20;
/// Largest state of one device. A patch may hold recordings.
/// Text around the longest state of a plug-in.
const MAX_STATE: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fate {
    Kept,
    Approximated,
    Dropped,
    /// A part of an older project, which something does today now.
    Turned,
    /// One that plays on as it did.
    Stayed,
}
impl Fate {
    pub fn name(self) -> &'static str {
        match self {
            Self::Kept => "Kept",
            Self::Approximated => "Approximated",
            Self::Dropped => "Dropped",
            Self::Turned => "Turned",
            Self::Stayed => "Stayed",
        }
    }
}
/// What became of the parts of a project, as lines to read. The same thing said
/// of several tracks or files is kept apart until it becomes one line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report(pub Vec<(Fate, String)>, Vec<Group>, usize);
#[derive(Clone, Debug, PartialEq)]
struct Group {
    fate: Fate,
    what: String,
    names: Vec<String>,
    count: usize,
}
impl Report {
    /// Lines beyond this are only counted.
    const MOST: usize = 200;
    fn add(&mut self, fate: Fate, text: String) {
        if self.0.iter().any(|l| l.1 == text) {
            return;
        }
        match self.0.len() < Self::MOST {
            true => self.0.push((fate, text)),
            false => self.2 += 1,
        }
    }
    pub fn kept(&mut self, text: impl Into<String>) {
        self.add(Fate::Kept, text.into());
    }
    pub fn rough(&mut self, text: impl Into<String>) {
        self.add(Fate::Approximated, text.into());
    }
    pub fn lost(&mut self, text: impl Into<String>) {
        self.add(Fate::Dropped, text.into());
    }
    pub fn turned(&mut self, text: impl Into<String>) {
        self.add(Fate::Turned, text.into());
    }
    pub fn stayed(&mut self, text: impl Into<String>) {
        self.add(Fate::Stayed, text.into());
    }
    pub fn count(&self, fate: Fate) -> usize {
        self.0.iter().filter(|l| l.0 == fate).count()
    }
    /// Say something of one of many names.
    fn of(&mut self, fate: Fate, what: impl Into<String>, name: impl Into<String>) {
        const SHOWN: usize = 6;
        let (what, name) = (what.into(), name.into());
        let known = |g: &&mut Group| g.fate == fate && g.what == what;
        let Some(g) = self.1.iter_mut().find(known) else {
            if self.1.len() == Self::MOST {
                self.2 += 1;
            } else {
                let names = vec![name];
                self.1.push(Group {
                    fate,
                    what,
                    names,
                    count: 1,
                });
            }
            return;
        };
        if !g.names.contains(&name) {
            g.count += 1;
            if g.names.len() < SHOWN {
                g.names.push(name);
            }
        }
    }
    /// Put the lines in order, once nothing more is said.
    fn sort(&mut self) {
        for g in std::mem::take(&mut self.1) {
            let more = match g.count - g.names.len() {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            let text = format!("{}: {}{more}", g.what, g.names.join(", "));
            self.add(g.fate, text);
        }
        self.0.sort_by_key(|l| l.0);
        let more = std::mem::take(&mut self.2);
        if more > 0 {
            let text = format!("{more} more things that this report has no room for");
            self.0.push((Fate::Dropped, text));
        }
    }
    /// What a finished project holds.
    fn contents(&mut self, s: &Session) {
        let mut parts = vec![];
        let mut say = |n: usize, one: &str, many: &str| match n {
            0 => {}
            1 => parts.push(format!("1 {one}")),
            n => parts.push(format!("{n} {many}")),
        };
        let lanes = || s.tracks.iter().map(|t| &t.lane);
        let slots = lanes().flat_map(|l| l.slots.iter().flatten().flatten());
        let curves = lanes().map(|l| {
            l.curves.len()
                + usize::from(!l.automation.is_empty())
                + usize::from(!l.pan_curve.is_empty())
        });
        say(s.tracks.len(), "track", "tracks");
        say(lanes().map(|l| l.clips.len()).sum(), "clip", "clips");
        say(slots.count(), "launcher clip", "launcher clips");
        let swept = s.swept().map(|r| launcher::sweeps::filled(s.sweeps(r)).count());
        let (one, many) = ("automation clip in a slot", "automation clips in slots");
        say(swept.sum(), one, many);
        say(s.folders.len(), "folder", "folders");
        say(s.routing.buses.len(), "bus", "buses");
        say(curves.sum(), "automation curve", "automation curves");
        say(
            s.markers.len(),
            "tempo or meter change",
            "tempo and meter changes",
        );
        say(s.cues.len(), "marker", "markers");
        self.kept(format!("{} BPM, {}", s.bpm, parts.join(", ")));
        self.sort();
    }
}
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (fate, text) in &self.0 {
            writeln!(f, "{}: {text}", fate.name())?;
        }
        Ok(())
    }
}

/// A project that was read from a file.
pub struct Imported {
    pub session: Session,
    pub title: String,
    pub report: Report,
    /// Where it came from.
    pub path: PathBuf,
}

/// Part of some audio as the bytes of a WAV file's samples.
fn frames(
    m: &Media,
    from: u64,
    len: u64,
    progress: &Progress,
    put: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    frames_at(m, Rate::FILE, (from, len), progress, put)
}
/// The same with the frames of a project at some rate.
fn frames_at(
    m: &Media,
    rate: Rate,
    (from, len): (u64, u64),
    progress: &Progress,
    put: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut reader = m.reader_at(rate)?;
    let mut block = vec![0f32; 1 << 15];
    let mut bytes = Vec::with_capacity(block.len() * 4);
    for at in (0..len).step_by(block.len() / 2) {
        let n = (len - at).min(block.len() as u64 / 2) as usize * 2;
        reader.read(from + at, &mut block[..n])?;
        bytes.clear();
        block[..n]
            .iter()
            .for_each(|x| bytes.extend_from_slice(&x.to_le_bytes()));
        put(&bytes)?;
        progress.step(bytes.len() as u64)?;
    }
    Ok(())
}

/// Kinds of projects that `open` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Dawproject,
    Als,
    Folder,
}
fn kind(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_str()?;
    if name == folder::PROJECT || path.is_dir() && path.join(folder::PROJECT).is_file() {
        return Some(Kind::Folder);
    }
    let ext = path.extension()?;
    if ext.eq_ignore_ascii_case("dawproject") {
        Some(Kind::Dawproject)
    } else if ext.eq_ignore_ascii_case("als") {
        Some(Kind::Als)
    } else {
        None
    }
}
/// Whether a file or folder is a project that `open` reads.
pub fn is_project(path: &Path) -> bool {
    kind(path).is_some()
}
/// Whether the format has no public description to hold the reader to.
pub fn is_experimental(path: &Path) -> bool {
    kind(path) == Some(Kind::Als)
}
/// Read a project of another program, or a project folder.
pub fn open(path: &Path, progress: &Progress) -> Result<Imported> {
    let mut report = Report::default();
    let read = match kind(path).context("TrackCraft does not know this kind of project")? {
        Kind::Dawproject => dawproject::read,
        Kind::Als => als::read,
        Kind::Folder => folder::read,
    };
    let (mut session, title) = read(path, progress, &mut report)?;
    // Nothing that a file names is run. The user picks each plug-in and
    // approves it on this computer.
    for name in session.hold_plugins() {
        report.rough(song::waits(&name));
    }
    session.settle_plugins();
    report.contents(&session);
    let title = match title.trim() {
        "" => decode::stem(path),
        t => song::clean(t),
    };
    Ok(Imported {
        session,
        title,
        report,
        path: path.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For trying real files of other programs, which are not kept here.
    #[test]
    #[ignore = "Reads the projects that TRACKCRAFT_READ names, one on each line"]
    fn read_projects() -> Result<()> {
        let Ok(list) = std::env::var("TRACKCRAFT_READ") else {
            eprintln!("Skipped: TRACKCRAFT_READ names no files");
            return Ok(());
        };
        for path in list.lines().map(Path::new) {
            let began = std::time::Instant::now();
            let read = open(path, &Progress::default());
            println!("== {} in {:?}", path.display(), began.elapsed());
            let read = match read {
                Ok(r) => r,
                Err(e) => {
                    println!("{e:#}");
                    continue;
                }
            };
            print!("{}", read.report);
            for t in &read.session.tracks {
                let l = &t.lane;
                let notes = l.sequence.as_ref().map_or(0, |s| s.notes.len());
                let slots = l.slots.iter().flatten().flatten().count();
                println!(
                    "  {:<28} {:.2} {:+.2} {} clips, {slots} slots, {notes} notes, {} curves",
                    l.name,
                    l.volume,
                    l.pan,
                    l.clips.len(),
                    l.curves.len()
                );
            }
            let temp = tempfile::tempdir()?;
            read.session.save(&temp.path().join("a.tcs"), false)?;
            Session::open(&temp.path().join("a.tcs"))?;
        }
        Ok(())
    }
}
