// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects and media from and for other programs.
//!
//! Every format is read into a `song::Song`, which is then built into a
//! project. What could not be carried over goes into a `Report` instead of
//! stopping the import. Files come from elsewhere: sizes are limited, nothing
//! a project names is run, and no path leads out of the archive or the folder
//! that the user chose.
#![allow(dead_code)] // Classic offers only part of this.
use super::{
    decode::{self, Layout},
    stretch::Progress,
    *,
};
use std::{collections::HashMap, fmt};

mod als;
mod dawproject;
mod export;
mod folder;
mod inflate;
mod rack;
mod smf;
mod song;
mod xml;
mod zip;

pub use dawproject::write as write_dawproject;
pub use export::{write_clips, write_parts};
pub use folder::write as write_folder;
pub use smf::{read as read_midi, write as write_midi, Music, Split};

/// Colours of the clip launcher, which clips and scenes may choose from.
const PALETTE: [u32; 12] = [
    0xE08A4A, 0xD9B84C, 0x93AD4C, 0x4FAE6A, 0x3FAE9E, 0x4BA8D0, 0x6595DE, 0x7F7FE0, 0xA583DB,
    0xD16F98, 0xD9695F, 0xA8A8AE,
];
/// Colours of tracks, in order.
const TRACKS: [u32; 6] = [0xE08A4A, 0x3FAE9E, 0x6595DE, 0xA583DB, 0xD16F98, 0x93AD4C];

/// The launcher's closest colour, counted from one.
fn nearest(rgb: u32) -> u8 {
    let part = |c: u32, i: u32| (c >> (8 * i) & 255) as i32;
    let far = |c: &u32| {
        (0..3)
            .map(|i| (part(*c, i) - part(rgb, i)).pow(2))
            .sum::<i32>()
    };
    let best = (0..PALETTE.len()).min_by_key(|&i| far(&PALETTE[i]));
    best.map_or(0, |i| i as u8 + 1)
}

/// Largest text of a project, unpacked.
const MAX_TEXT: u64 = 256 << 20;
const MAX_STATE: u64 = 16 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fate {
    Kept,
    Approximated,
    Dropped,
}
impl Fate {
    pub fn name(self) -> &'static str {
        match self {
            Self::Kept => "Kept",
            Self::Approximated => "Approximated",
            Self::Dropped => "Dropped",
        }
    }
}
/// What became of the parts of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report(pub Vec<(Fate, String)>);
impl Report {
    /// Lines beyond this are only counted.
    const MOST: usize = 200;
    fn add(&mut self, fate: Fate, text: String) {
        if self.0.len() < Self::MOST && !self.0.iter().any(|l| l.1 == text) {
            self.0.push((fate, text));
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
    pub fn count(&self, fate: Fate) -> usize {
        self.0.iter().filter(|l| l.0 == fate).count()
    }
    fn sort(&mut self) {
        self.0.sort_by_key(|l| l.0);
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
        say(s.routing.buses.len(), "bus", "buses");
        say(curves.sum(), "automation curve", "automation curves");
        say(
            s.markers.len(),
            "tempo or meter change",
            "tempo and meter changes",
        );
        self.kept(format!("{} at {} BPM", parts.join(", "), s.bpm));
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
    let mut reader = m.reader()?;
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
    Live,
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
        Some(Kind::Live)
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
    kind(path) == Some(Kind::Live)
}
/// Read a project of another program, or a project folder.
pub fn open(path: &Path, progress: &Progress) -> Result<Imported> {
    let mut report = Report::default();
    let read = match kind(path).context("TrackCraft does not know this kind of project")? {
        Kind::Dawproject => dawproject::read,
        Kind::Live => als::read,
        Kind::Folder => folder::read,
    };
    let (session, title) = read(path, progress, &mut report)?;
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
