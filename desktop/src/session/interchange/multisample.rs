// SPDX-License-Identifier: GPL-3.0-or-later
//! Sounds made of several samples, from and for other programs: SFZ text with
//! audio files beside it, SF2, the open archive with a list in XML, and a file
//! of our own that holds the samples with their mapping.
//!
//! Files come from elsewhere. Every size they state is checked against what
//! is there before anything is made from it, and what cannot be carried over
//! goes into a report instead of stopping the import. Samples are copied into
//! the project like any other, so none of these files is needed afterwards.
use super::Report;
use crate::{
    audio::instruments::{Kind, Own, Patch, Zone, CHOKES, MAX_ZONES},
    session::{
        bank::{self, Bank},
        decode::{self, Hint},
        stretch::Progress,
        *,
    },
};
use std::collections::HashMap;

mod bundle;
mod open;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod round_tests;
mod sf2;
mod sfz;
#[cfg(test)]
mod tests;

pub use bundle::{write, EXTENSION};
pub use open::{misses, write_open, OPEN};
pub use sf2::{programs, Program};

/// Samples and how the sampler plays them.
pub struct Sound {
    pub patch: Patch,
    pub bank: Bank,
    pub report: Report,
}
/// Which of these formats a file is in, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Sfz,
    Sf2,
    Bundle,
    Open,
}
impl Format {
    pub fn of(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "sfz" => Some(Self::Sfz),
            "sf2" => Some(Self::Sf2),
            EXTENSION => Some(Self::Bundle),
            OPEN => Some(Self::Open),
            _ => None,
        }
    }
}
/// Read a sound. `program` chooses one of an SF2 file, in the order of
/// `programs`.
pub fn read(path: &Path, program: usize, progress: &Progress) -> Result<Sound> {
    let mut out = match Format::of(path).context("Not a file with several samples")? {
        Format::Sfz => sfz::read(path, progress)?,
        Format::Sf2 => sf2::read(path, program, progress)?,
        Format::Bundle => bundle::read(path, progress)?,
        Format::Open => open::read(path, progress)?,
    };
    out.report.sort();
    let frames: Vec<u64> = out.bank.iter().map(|m| m.frames).collect();
    ensure!(
        out.patch.zones.iter().all(Zone::valid) && out.patch.fits(&frames),
        "The mapping of this file is damaged"
    );
    if out.patch.name.is_empty() {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        out.patch.name = tidy(&name, 40);
    }
    Ok(out)
}
/// Text from a file as a name.
fn tidy(text: &str, most: usize) -> String {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect();
    text.trim().to_string()
}
/// A sampler that plays samples as they are, for what comes from elsewhere.
fn plain() -> Patch {
    let mut p = Patch::new(Kind::Sampler);
    for (id, value) in [
        ("play.level", 0.),
        ("filter.cutoff", 20_000.),
        ("filter.track", 0.),
        ("filter.envelope", 0.),
        ("filter.resonance", 0.),
        ("amp_env.attack", 0.),
        ("amp_env.velocity", 100.),
        ("more.layers", 8.),
        ("voice.count", 48.),
    ] {
        assert!(p.set(id, value), "{id}");
    }
    p
}
/// Audio files that are read once however many zones play them.
struct Shelf<'a> {
    bank: Bank,
    known: HashMap<PathBuf, Option<(u16, f64, Hint)>>,
    progress: &'a Progress,
}
impl<'a> Shelf<'a> {
    fn new(progress: &'a Progress) -> Self {
        Self {
            bank: vec![],
            known: HashMap::new(),
            progress,
        }
    }
    /// Place in the bank, our frames for each frame of the file, and what the
    /// file says about itself. None if it cannot be read.
    fn take(&mut self, path: &Path) -> Result<Option<(u16, f64, Hint)>> {
        if let Some(known) = self.known.get(path) {
            return Ok(*known);
        }
        self.progress.step(0)?;
        let read = decode::decode(path, Default::default(), self.progress);
        self.progress.step(0)?;
        let found = match read {
            Ok(mut d) => match d.parts.pop() {
                Some(part) => {
                    let scale = RATE as f64 / d.info.rate.max(1) as f64;
                    let place = self.add(part.media)?;
                    Some((place, scale, d.info.hint))
                }
                None => None,
            },
            Err(_) => None,
        };
        self.known.insert(path.into(), found);
        Ok(found)
    }
    fn add(&mut self, media: Arc<Media>) -> Result<u16> {
        ensure!(
            self.bank.len() < bank::MAX_SAMPLES,
            "This sound has more than {} samples",
            bank::MAX_SAMPLES
        );
        self.bank.push(media);
        Ok((self.bank.len() - 1) as u16)
    }
}
/// Numbers of choke groups that fit ours, in the order they come up.
#[derive(Default)]
struct Groups(Vec<i64>);
impl Groups {
    fn of(&mut self, number: i64, report: &mut Report) -> u8 {
        if number == 0 {
            return 0;
        }
        if let Some(i) = self.0.iter().position(|n| *n == number) {
            return i as u8 + 1;
        }
        if self.0.len() == CHOKES as usize {
            report.lost(format!("Choke groups after the first {CHOKES}"));
            return 0;
        }
        self.0.push(number);
        self.0.len() as u8
    }
}
/// A loop as our zones need it, or none if there is no room for one.
fn fit(z: &mut Zone, turn: Option<(u64, u64)>, fade: u64) {
    z.repeat = turn
        .map(|(a, b)| (a.max(z.start), b.min(z.end)))
        .filter(|(a, b)| a < b);
    z.fade = z
        .repeat
        .map_or(0, |(a, b)| fade.min(Zone::room(z.start, a, b)));
}
