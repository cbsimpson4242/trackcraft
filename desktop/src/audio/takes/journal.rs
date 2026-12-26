// SPDX-License-Identifier: GPL-3.0-or-later
//! A note beside the files of a recording for as long as they are in no project
//! file and no recovery copy. If the program dies, the next one finds it and
//! knows where the takes were being recorded, and for which project.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    pub pid: u32,
    /// Name of the project, and its file if it has one.
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// The user was asked once and has put it off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub later: bool,
    pub lanes: Vec<Entry>,
    /// Performance frame where the transport began, and what it repeats.
    pub start: u64,
    pub lap: Option<(u64, u64)>,
    /// The only time that is recorded.
    pub punch: Option<(u64, u64)>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Name of the track.
    pub name: String,
    pub file: PathBuf,
    /// Performance frame that its first frame belongs to.
    pub place: i64,
}

/// A journal on disk. It goes once everything is in a file of the project.
pub struct Open {
    path: PathBuf,
    pub now: Journal,
}
impl Open {
    pub fn new(dir: &Path, mut now: Journal) -> Result<Self> {
        now.pid = std::process::id();
        let made = tempfile::Builder::new()
            .prefix("Take-")
            .suffix(".journal")
            .tempfile_in(dir)?;
        let (_, path) = made.keep()?;
        let open = Self { path, now };
        open.write()?;
        Ok(open)
    }
    /// Look after one that another program has left, as if it were our own.
    pub fn adopt(path: PathBuf, mut now: Journal) -> Result<Self> {
        (now.pid, now.later) = (std::process::id(), false);
        let open = Self { path, now };
        open.write()?;
        Ok(open)
    }
    pub fn write(&self) -> Result<()> {
        session::atomic_file(&self.path, true, |f| {
            Ok(serde_json::to_writer_pretty(f, &self.now)?)
        })
    }
    pub fn close(self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
/// Whether a program of this kind still runs under a number.
fn runs(pid: u32) -> bool {
    let exe = |pid: String| std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let name = |p: PathBuf| p.file_name().map(|n| n.to_owned());
    match (exe(pid.to_string()), exe("self".into())) {
        (Some(a), Some(b)) => name(a) == name(b),
        // Somebody else's, or gone.
        _ => false,
    }
}
/// Do not ask about it again. It stays for whoever looks for it.
pub fn put_off(path: &Path, j: &mut Journal) -> Result<()> {
    j.later = true;
    session::atomic_file(path, true, |f| Ok(serde_json::to_writer_pretty(f, &j)?))
}
/// What programs that are gone have left in a folder.
pub fn left(dir: &Path) -> Vec<(PathBuf, Journal)> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut out: Vec<_> = files
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == "journal"))
        .filter_map(|p| {
            let read = File::open(&p).ok()?;
            let j: Journal = serde_json::from_reader(BufReader::new(read)).ok()?;
            (!runs(j.pid)).then_some((p, j))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
/// Scratch files of programs that are gone. Nothing needs them.
pub fn sweep(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = f.file_name();
        let ours = name.to_string_lossy().starts_with(".tape-");
        let old = f.metadata().and_then(|m| m.modified()).ok();
        // Another program may be writing to one. Those are never this old.
        let old = old.and_then(|t| t.elapsed().ok());
        if ours && old.is_some_and(|t| t > Duration::from_secs(86_400 * 7)) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
/// The audio of a take that was cut off, at the rate of the timeline.
pub fn read(e: &Entry) -> Result<session::Track> {
    super::file::mend(&e.file).with_context(|| format!("Check {}", e.file.display()))?;
    session::import(&e.file)
}
