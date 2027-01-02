// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in files of their own, to be found again by name.
//!
//! One clip is one JSON file with everything in it. It says nothing about the
//! project or the computer that it is from. Everything that lists, reads or
//! writes them goes through `Library`.
use crate::lang::own;
use super::{bake::Rule, *};
use std::path::PathBuf;

const FORMAT: &str = "TrackCraft automation clip";
const VERSION: u32 = 1;
const ENDING: &str = "json";
/// Largest file that is read.
const LARGEST: u64 = 64 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Saved {
    format: String,
    version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "zero")]
    pub color: u8,
    /// The kind of lane that it was made for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Layer>,
    /// Parts of a quarter note that it takes.
    pub beats: u64,
    pub offset: u64,
    #[serde(default = "even", skip_serializing_if = "is_even")]
    pub pace: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<(u64, u64)>,
    pub points: Vec<Point>,
}
impl Saved {
    pub fn of(b: &Block, kind: Option<Layer>, map: &[Section], name: &str) -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            name: name.into(),
            color: b.color,
            kind,
            beats: Rule::new(map, b.at).unit(b.end()).max(1.) as u64,
            offset: b.offset,
            pace: b.pace,
            cycle: b.cycle,
            points: b.points.clone(),
        }
    }
    /// The block from a frame on, over the same beats.
    pub fn block(&self, map: &[Section], at: u64) -> Block {
        let end = Rule::new(map, at).frame(self.beats as f64);
        Block {
            at,
            len: end.saturating_sub(at).max(1),
            name: self.name.clone(),
            color: self.color,
            muted: false,
            offset: self.offset,
            pace: self.pace,
            cycle: self.cycle,
            link: 0,
            turn: 0,
            points: self.points.clone(),
        }
    }
    fn check(&self) -> Result<()> {
        ensure!(self.format == FORMAT, "This is not an automation clip");
        ensure!(
            self.version == VERSION,
            "This automation clip is from a newer version"
        );
        let trial = Block {
            at: 0,
            len: 1,
            ..self.block(&Session::default().sections(), 0)
        };
        ensure!(
            trial.valid() && (1..=ROOM * 1024).contains(&self.beats),
            "This automation clip is damaged"
        );
        Ok(())
    }
}

/// A folder with automation clips.
pub struct Library {
    folder: PathBuf,
}
impl Library {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }
    /// Where a clip of this name is or would be.
    pub fn path(&self, name: &str) -> PathBuf {
        let safe = |c: char| match c {
            c if c.is_alphanumeric() || " -_()+".contains(c) => c,
            _ => '_',
        };
        let file: String = name.trim().chars().map(safe).take(80).collect();
        self.folder.join(format!("{}.{ENDING}", file.trim()))
    }
    /// The names of all of them, in order.
    pub fn list(&self) -> Vec<String> {
        let Ok(all) = std::fs::read_dir(&self.folder) else {
            return vec![];
        };
        let mut out: Vec<String> = all
            .filter_map(|e| {
                let path = e.ok()?.path();
                let known = path.extension()?.to_str()? == ENDING && path.is_file();
                known.then(|| Some(path.file_stem()?.to_str()?.to_string()))?
            })
            .collect();
        out.sort_by_key(|n| (n.to_lowercase(), n.clone()));
        out
    }
    pub fn load(&self, name: &str) -> Result<Saved> {
        let file = File::open(self.path(name)).with_context(|| told!("There is no {name}", name = own(name)))?;
        let saved: Saved = serde_json::from_reader(BufReader::new(file.take(LARGEST)))
            .context("This is not an automation clip")?;
        saved.check()?;
        Ok(saved)
    }
    /// Write a new file. One that is there stays, unless it is to be replaced.
    pub fn save(&self, saved: &Saved, replace: bool) -> Result<PathBuf> {
        ensure!(!saved.name.trim().is_empty(), "Give it a name first");
        saved.check()?;
        let path = self.path(&saved.name);
        ensure!(
            replace || !path.exists(),
            "There is an automation clip with this name already"
        );
        std::fs::create_dir_all(&self.folder)?;
        let data = serde_json::to_vec_pretty(saved)?;
        atomic_file(&path, replace, |f| Ok(f.write_all(&data)?))?;
        Ok(path)
    }
}
