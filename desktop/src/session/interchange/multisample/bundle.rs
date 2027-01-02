// SPDX-License-Identifier: GPL-3.0-or-later
//! Our own file for a sampler: a ZIP archive with the settings and zones as
//! text, and every sample as a WAV file that other programs can read too.
use super::{super::zip::*, *};
use std::io::BufWriter;

pub const EXTENSION: &str = "tcsampler";
const FORMAT: &str = "trackcraft-sampler";
const VERSION: u32 = 1;
const MAPPING: &str = "mapping.json";
/// Largest text of a mapping.
const MOST: u64 = 32 << 20;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    format: String,
    version: u32,
    sound: Patch,
    /// Files in the order that zones count them.
    samples: Vec<String>,
}
/// Letters that every system can have in a file name.
fn plain_name(name: &str) -> String {
    let fine = |c: char| match c.is_alphanumeric() || " -_#.".contains(c) {
        true => c,
        false => '_',
    };
    let name: String = name.chars().map(fine).take(40).collect();
    name.trim_matches([' ', '.']).to_string()
}

/// Write a sampler with its samples. Refuses to replace a file.
pub fn write(path: &Path, patch: &Patch, bank: &Bank, progress: &Progress) -> Result<()> {
    ensure!(patch.kind == Kind::Sampler, "Only samplers can be written");
    ensure!(!patch.zones.is_empty(), "Add a sample first");
    // Automation of the project means nothing elsewhere.
    let mut sound = patch.clone();
    sound.zones.iter_mut().for_each(|z| z.id = 0);
    let used = sound.compact();
    let all: Vec<&Arc<Media>> = used
        .iter()
        .map(|i| bank.get(*i as usize).context("Missing sample"))
        .collect::<Result<_>>()?;
    let samples: Vec<String> = (0..all.len())
        .map(|i| {
            let mine = sound.zones.iter().find(|z| z.sample as usize == i);
            let name = plain_name(mine.map_or("", |z| &z.name));
            format!("samples/{:03} {name}.wav", i + 1).replace(" .wav", ".wav")
        })
        .collect();
    let mapping = serde_json::to_vec_pretty(&Mapping {
        format: FORMAT.into(),
        version: VERSION,
        sound,
        samples: samples.clone(),
    })?;
    progress.begin(all.iter().map(|m| m.frames * 8).sum());
    atomic_file(path, false, |out| {
        let mut zip = Builder::new(BufWriter::with_capacity(1 << 18, out));
        zip.text(MAPPING, &mapping)?;
        for (name, m) in samples.iter().zip(&all) {
            let head = media::header(m.frames)?;
            zip.stored(name, head.len() as u64 + m.frames * 8, |put| {
                put(&head)?;
                super::super::frames(m, 0, m.frames, progress, put)
            })?;
        }
        zip.finish()?;
        Ok(())
    })
}

pub(super) fn read(path: &Path, progress: &Progress) -> Result<Sound> {
    let mut zip = Archive::open(BufReader::new(File::open(path)?))?;
    let text = zip
        .read(MAPPING, MOST)
        .context("This is not a sampler file")?;
    // The version comes first, as later ones may hold what this cannot read.
    let head: serde_json::Value = serde_json::from_slice(&text)?;
    ensure!(
        head.get("format").and_then(|f| f.as_str()) == Some(FORMAT),
        "This is not a sampler file"
    );
    let version = head.get("version").and_then(|v| v.as_u64());
    ensure!(
        version == Some(VERSION.into()),
        "This sampler file was made by a later version"
    );
    let mapping: Mapping = serde_json::from_value(head)?;
    ensure!(
        mapping.sound.kind == Kind::Sampler && mapping.samples.len() <= bank::MAX_SAMPLES,
        "The mapping of this file is damaged"
    );
    let mut bank = vec![];
    for name in &mapping.samples {
        let mut file = NamedTempFile::new()?;
        zip.copy(&inside(name)?, &mut file, |_| progress.step(0))?;
        let mut done = decode::decode(file.path(), Default::default(), progress)?;
        bank.push(done.parts.pop().context("A sample is empty")?.media);
    }
    let mut report = Report::default();
    report.kept(told!("{zones} zones", zones = mapping.sound.zones.len()));
    Ok(Sound {
        patch: mapping.sound,
        bank,
        report,
    })
}
