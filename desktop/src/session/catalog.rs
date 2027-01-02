// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects that are not open: what can be said about a file without reading
//! its audio, and an index of all of them in the folders that hold projects.
//!
//! A file is only ever read here, through the same checks that opening it
//! makes, so whatever the program can open can be listed.
use super::*;
use std::time::UNIX_EPOCH;

pub mod inside;
mod scan;
pub mod shelf;
mod sketch;
pub mod usual;
#[cfg(test)]
mod inside_tests;
#[cfg(test)]
mod shelf_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod usual_tests;
#[cfg(test)]
pub use scan::List;
pub use scan::{Index, Wish};
pub use sketch::{Sketch, Sort};

/// Whether a file is still the same: its time in nanoseconds, and its size.
pub type Stamp = (u64, u64);
pub fn stamp(m: &std::fs::Metadata) -> Stamp {
    let since = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    (since.map_or(0, |d| d.as_nanos() as u64), m.len())
}

/// What a project says about itself before its audio begins.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Glance {
    pub frames: u64,
    /// The first tempo, in millionths of a beat per minute.
    pub tempo: u64,
    /// The tempo changes on the way.
    pub moves: bool,
    /// What its engine runs at.
    #[serde(skip_serializing_if = "is_file")]
    pub rate: Rate,
    pub tracks: usize,
    pub title: String,
    pub author: String,
    pub comment: String,
}
impl Glance {
    fn of(m: &Manifest) -> Self {
        let clips = m.tracks.iter().flat_map(|t| &t.0.clips);
        // Lengths come from outside, so a sum may be anything.
        let end = |c: &Clip| c.start.saturating_add(c.len);
        let later = |b: Bpm| b != m.bpm;
        Self {
            frames: clips.map(end).max().unwrap_or(0).min(MAX_FRAMES),
            tempo: m.bpm.micros(),
            moves: m.tempo.points.iter().any(|p| later(p.bpm))
                || m.markers.iter().any(|p| later(p.bpm)),
            rate: m.rate,
            tracks: m.tracks.len(),
            title: m.info.title.clone(),
            author: m.info.author.clone(),
            comment: m.info.comments.clone(),
        }
    }
    /// Its rate in words, unless that is the usual one.
    pub fn rate_name(&self) -> Option<String> {
        (self.rate != Rate::FILE).then(|| self.rate.name())
    }
    pub fn bpm(&self) -> Bpm {
        Bpm::of_micros(self.tempo.min(u32::MAX as u64) as u32)
    }
}
/// What is known of one project file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub path: PathBuf,
    pub stamp: Stamp,
    /// None if it cannot be opened, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Glance>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trouble: String,
    /// The file is no longer there. What it was is still known.
    #[serde(skip)]
    pub gone: bool,
}
impl Found {
    /// Look into a file that has this stamp.
    fn read(path: &Path, stamp: Stamp) -> Self {
        let (seen, trouble) = match glance(path) {
            Ok(g) => (Some(g), String::new()),
            Err(e) => (None, format!("{e:#}")),
        };
        Self {
            path: path.into(),
            stamp,
            seen,
            trouble,
            gone: false,
        }
    }
    pub fn name(&self) -> String {
        let name = self.path.file_stem().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }
    /// All of these words are in its name, its folder or what it says. They are
    /// in lower case.
    pub fn fits(&self, words: &[String]) -> bool {
        let mut text = vec![
            self.name().to_lowercase(),
            self.folder().to_string_lossy().to_lowercase(),
        ];
        if let Some(g) = &self.seen {
            text.extend([&g.title, &g.author, &g.comment].map(|t| t.to_lowercase()));
        }
        words.iter().all(|w| text.iter().any(|t| t.contains(w)))
    }
}
/// The words of a search, as `Found::fits` wants them.
pub fn words(search: &str) -> Vec<String> {
    search.split_whitespace().map(str::to_lowercase).collect()
}

/// The rows of a project file with what lies on them, for a small picture.
pub fn sketch(path: &Path) -> Result<Sketch> {
    let (m, _) = manifest(path)?;
    Ok(Sketch::of(&m))
}
/// Read what a project file says before its audio, without touching the rest.
/// A file that was only written in part is refused.
pub fn glance(path: &Path) -> Result<Glance> {
    let (m, _) = manifest(path)?;
    Ok(Glance::of(&m))
}
fn manifest(path: &Path) -> Result<(Manifest, BufReader<File>)> {
    // Never wait for a pipe or a device that has such a name.
    ensure!(path.is_file(), "Select a regular .tcs project file");
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut input = BufReader::new(file);
    let m = Session::head(&mut input, size.saturating_sub(8))?;
    use std::io::Seek;
    let first = input.stream_position()?;
    let audio = m.tracks.iter().map(|t| t.1);
    let audio = audio.chain(m.tapes.iter().map(|t| t.1));
    let rest = audio.chain(m.samples.sizes().iter().copied());
    let rest = rest.chain(m.states.iter().copied());
    let whole = rest.fold(first, |a, b| a.saturating_add(b));
    ensure!(size >= whole, "Truncated project audio");
    Ok((m, input))
}

/// How a list of projects is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Order {
    /// The latest first.
    #[default]
    Date,
    Name,
}
impl Order {
    pub fn sort<T: std::borrow::Borrow<Found>>(self, all: &mut [T]) {
        let name = |f: &Found| (f.name().to_lowercase(), f.path.clone());
        match self {
            Self::Name => all.sort_by_cached_key(|f| name(f.borrow())),
            Self::Date => all.sort_by_cached_key(|f| {
                let f = f.borrow();
                (std::cmp::Reverse(f.stamp.0), name(f))
            }),
        }
    }
}
