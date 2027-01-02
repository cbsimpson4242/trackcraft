// SPDX-License-Identifier: GPL-3.0-or-later
//! Saving over a project without ever risking it. The new version is written
//! to a file of its own beside the old one, brought to the disk and compared
//! byte by byte with what was meant to be written. Only then the old version
//! becomes the backup and the new one takes its name. Whatever goes wrong
//! before that leaves the project as it was.
use super::*;
use std::{io::Read, os::unix::fs::MetadataExt};

/// Tells whether a file is still the one that was read or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Stamp {
    len: u64,
    time: (i64, i64),
    place: (u64, u64),
}
impl Stamp {
    /// None if there is no such file.
    pub fn of(path: &Path) -> Option<Self> {
        Some(Self::told(&std::fs::metadata(path).ok()?))
    }
    /// That of a file by what the system says about it.
    pub(super) fn told(m: &std::fs::Metadata) -> Self {
        Self {
            len: m.len(),
            time: (m.mtime(), m.mtime_nsec()),
            place: (m.dev(), m.ino()),
        }
    }
    #[cfg(test)]
    pub fn len(&self) -> u64 {
        self.len
    }
}
/// What is expected at the place that is written to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Expect {
    /// Nothing. A file that turned up meanwhile is kept.
    Nothing,
    /// This version, or nothing if it was moved away.
    Version(Stamp),
    /// The user has agreed to replace whatever is there.
    Anything,
}
/// Moments at which writing can fail. Tests make it do so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// After this many bytes.
    Write(u64),
    Flush,
    /// Reading back what was written.
    Check,
    /// Making the old version the backup.
    Backup,
    /// The new version is complete, but has not taken the name yet.
    Swap,
}
/// Asked before every step. An error stands for one of the system.
pub type Watch<'a> = &'a dyn Fn(Step) -> io::Result<()>;

/// The one earlier version that is kept beside a project.
pub fn backup_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".bak");
    path.with_file_name(name)
}
fn parts(path: &Path) -> Result<(&Path, String)> {
    let name = path.file_name().context("Missing file name")?;
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let mark = format!(".{}.saving-", name.to_string_lossy());
    Ok((dir.unwrap_or(Path::new(".")), mark))
}

struct Counted<'a> {
    file: &'a mut File,
    done: u64,
    watch: Watch<'a>,
}
impl Write for Counted<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        (self.watch)(Step::Write(self.done))?;
        let n = self.file.write(data)?;
        self.done += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
/// Takes a second copy of the same bytes and compares it with the file.
struct Compared<R> {
    file: R,
    buffer: Vec<u8>,
}
impl<R: Read> Write for Compared<R> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buffer.resize(data.len(), 0);
        self.file.read_exact(&mut self.buffer)?;
        if self.buffer != data {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The disk does not hold what was written",
            ));
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Session {
    /// Write a project file, or a newer version of one, and keep the version
    /// before as its backup. Returns what tells the new file apart.
    pub fn save_over(&self, path: &Path, expect: Expect, watch: Watch<'_>) -> Result<Stamp> {
        ensure!(
            path.extension().is_some_and(|s| s == "tcs"),
            "Use a .tcs project filename"
        );
        let agrees = || match (expect, Stamp::of(path)) {
            (Expect::Anything, _) | (_, None) => true,
            (Expect::Nothing, Some(_)) => false,
            (Expect::Version(v), Some(now)) => v == now,
        };
        let changed = "The file was changed by something else meanwhile. Save again to decide";
        ensure!(agrees(), "{changed}");
        let (dir, mark) = parts(path)?;
        let mut tmp = tempfile::Builder::new()
            .prefix(&format!("{mark}{}-", std::process::id()))
            .tempfile_in(dir)
            .with_context(|| format!("Cannot write in {}", dir.display()))?;
        if let Ok(m) = std::fs::metadata(path) {
            // It stays readable for whoever could read it.
            tmp.as_file().set_permissions(m.permissions())?;
        }
        let mut write = || -> Result<()> {
            let mut out = Counted {
                file: tmp.as_file_mut(),
                done: 0,
                watch,
            };
            self.write_to(&mut out)?;
            watch(Step::Flush)?;
            tmp.as_file().sync_all()?;
            Ok(())
        };
        write().context("Not saved, the file is as it was")?;
        let check = || -> Result<()> {
            watch(Step::Check)?;
            let file = BufReader::with_capacity(1 << 18, File::open(tmp.path())?);
            let mut copy = Compared {
                file,
                buffer: vec![],
            };
            self.write_to(&mut copy)?;
            ensure!(copy.file.read(&mut [0])? == 0, "The file is too long");
            // What is ahead of the audio can be understood again.
            let mut head = File::open(tmp.path())?;
            let mut size = [0; 16];
            head.read_exact(&mut size)?;
            let size = u64::from_le_bytes(size[8..].try_into()?);
            let _: Manifest = serde_json::from_reader(BufReader::new(head.take(size)))?;
            Ok(())
        };
        check().context("Not saved, as reading it back failed. The file is as it was")?;
        ensure!(agrees(), "{changed}");
        if path.exists() {
            let back = || -> Result<()> {
                watch(Step::Backup)?;
                let old = tempfile::Builder::new()
                    .prefix(&format!("{mark}{}-", std::process::id()))
                    .tempfile_in(dir)?
                    .into_temp_path();
                std::fs::remove_file(&old)?;
                // Another name for the old version. The project is never
                // without a file, not even for a moment.
                if std::fs::hard_link(path, &old).is_err() {
                    // Some disks cannot do that.
                    std::fs::copy(path, &old)?;
                    File::open(&old)?.sync_all()?;
                }
                let name = old.to_path_buf();
                old.persist(backup_of(path))?;
                // Renaming does nothing where both are the same file already,
                // as after a crash right behind this step.
                let _ = std::fs::remove_file(name);
                Ok(())
            };
            back().context("Not saved, as the version before could not be kept")?;
        }
        watch(Step::Swap).context("Not saved, the file is as it was")?;
        if expect == Expect::Nothing {
            tmp.persist_noclobber(path)?;
        } else {
            tmp.persist(path)?;
        }
        // From here on the project is saved, whatever else happens.
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
        sweep(dir, &mark);
        Stamp::of(path).context("The saved file is gone again")
    }
}
/// Remove what a program that broke off while saving has left behind.
fn sweep(dir: &Path, mark: &str) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    for f in files.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(mark) else {
            continue;
        };
        let owner = rest.split('-').next().and_then(|n| n.parse::<u32>().ok());
        if owner.is_some_and(|p| !Path::new(&format!("/proc/{p}")).exists()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

#[cfg(test)]
#[path = "saving_tests.rs"]
mod tests;
