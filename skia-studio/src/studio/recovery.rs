// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding unsaved work again after the program broke off. While there is any,
//! a small file beside the settings says which recovery copies belong to this
//! run of the program. It goes with an orderly end. One whose program is gone
//! means that the end was not orderly, and the next start offers the copies.
use super::{
    entry::{Ask, Matter},
    *,
};
use audio::takes::journal as reels;
use session::saving::Stamp;
use std::fs;

/// Unsaved work, and the project file it belongs to.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Lost {
    pub copy: PathBuf,
    pub title: String,
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// The version of that file the work went on from.
    #[serde(default)]
    pub version: Option<Stamp>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Record {
    pid: u32,
    /// Tell this process from a later one with the same number.
    started: u64,
    boot: String,
    work: Vec<Lost>,
}
/// When a process started, or None if it does not run.
fn started(pid: u32) -> Option<u64> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name in brackets may hold anything, so count from its end.
    let rest = text.rsplit_once(") ")?.1;
    rest.split(' ').nth(19)?.parse().ok()
}
fn boot() -> String {
    let id = fs::read_to_string("/proc/sys/kernel/random/boot_id");
    id.unwrap_or_default().trim().into()
}
impl Record {
    fn alive(&self) -> bool {
        self.boot == boot() && started(self.pid) == Some(self.started)
    }
}

#[derive(Default)]
pub struct Journal {
    /// Folder of these records. None keeps none, as in tests.
    dir: Option<PathBuf>,
    /// Unsaved work with a copy, by the key of its project.
    work: Vec<(u64, Lost)>,
    /// What an earlier run has left, and its records.
    pub(super) found: Vec<Lost>,
    records: Vec<PathBuf>,
}
impl Journal {
    fn path(&self) -> Option<PathBuf> {
        let name = format!("{}.json", std::process::id());
        Some(self.dir.as_ref()?.join(name))
    }
    /// The newest copies of unsaved work are never thinned out.
    pub fn holds(&self, copy: &Path) -> bool {
        let mut all = self.work.iter().map(|w| &w.1).chain(&self.found);
        all.any(|l| l.copy == copy)
    }
    fn write(&self) -> Result<()> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        if self.work.is_empty() {
            return match fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        let pid = std::process::id();
        let record = Record {
            pid,
            started: started(pid).unwrap_or(0),
            boot: boot(),
            work: self.work.iter().map(|w| w.1.clone()).collect(),
        };
        // Renamed into place, but not waited for: it guards against the
        // program breaking off, and the window must not stall for the disk.
        let part = path.with_extension("part");
        fs::create_dir_all(path.parent().context("Missing folder")?)?;
        fs::write(&part, serde_json::to_vec_pretty(&record)?)?;
        Ok(fs::rename(&part, &path)?)
    }
    /// Read what programs that are gone have left behind.
    fn look(&mut self) {
        let Some(dir) = &self.dir else { return };
        for f in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = f.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let read = fs::read(&path).ok();
            let record = read.and_then(|d| serde_json::from_slice::<Record>(&d).ok());
            match record {
                Some(r) if r.alive() => continue,
                Some(r) => {
                    let there = r.work.into_iter().filter(|l| l.copy.is_file());
                    self.found.extend(there);
                }
                None => {}
            }
            self.records.push(path);
        }
        if self.found.is_empty() {
            self.settled();
        }
    }
    /// What was found has been dealt with.
    fn settled(&mut self) {
        self.found.clear();
        for path in self.records.drain(..) {
            let _ = fs::remove_file(path);
        }
    }
}

impl Studio {
    /// Begin to keep records in this folder, and offer what is left there from
    /// a run that broke off.
    pub fn open_journal(&mut self, dir: Option<PathBuf>) {
        self.prefs.journal.dir = dir;
        self.prefs.journal.look();
        let found = &self.prefs.journal.found;
        // Takes that were being recorded, or that no file has yet.
        let left = self.tape.left.iter().filter(|l| !l.1.later);
        let left: Vec<_> = left.collect();
        if found.is_empty() && left.is_empty() {
            return;
        }
        let line = |l: &Lost| {
            let at = l.copy.metadata().and_then(|m| m.modified());
            let when = at.map_or(String::new(), projects::ago);
            told!("{title}   •   {when}", title = l.title, when)
        };
        let mut lines: Vec<String> = found.iter().take(5).map(line).collect();
        if found.len() > 5 {
            lines.push(told!("and {found} more", found = found.len() - 5));
        }
        for (path, j) in left.iter().take(3) {
            let at = path.metadata().and_then(|m| m.modified());
            let when = at.map_or(String::new(), projects::ago);
            let takes = arrange::count(j.lanes.len(), "recording");
            lines.push(told!("{takes} in {title}   •   {when}", takes, title = j.title, when));
        }
        if left.len() > 3 {
            lines.push(told!("and {left} more", left = left.len() - 3));
        }
        let leave = match left.is_empty() {
            true => "Leave in snapshots",
            false => "Not now",
        };
        lines.push(say("Esc asks again at the next start.").into());
        self.ask(Ask {
            matter: Matter::Recover,
            title: say("TrackCraft ended with unsaved work last time").into(),
            lines,
            choices: vec!["Recover", leave],
            at: 0,
        });
    }
    pub(super) fn recover_answer(&mut self, n: usize) -> Result<()> {
        if n != 0 {
            let copies = !self.prefs.journal.found.is_empty();
            self.prefs.journal.settled();
            let key = self.key_text("project.versions");
            let mut said = vec![];
            if copies {
                said.push(told!("The copies are among the snapshots, {key}", key));
            }
            for (path, j) in &mut self.tape.left {
                reels::put_off(path, j)?;
            }
            if !self.tape.left.is_empty() {
                said.push(say("Recordings wait on the Takes page, F2").into());
            }
            self.status = said.join("   •   ").into();
            return Ok(());
        }
        let (mut back, mut trouble) = (0, None);
        for lost in std::mem::take(&mut self.prefs.journal.found) {
            match self.recover(&lost) {
                Ok(()) => back += 1,
                Err(e) => trouble = Some(told!("{title}: {e:#}", title = lost.title, e)),
            }
        }
        self.prefs.journal.settled();
        let takes = match self.takes_home() {
            Ok(n) => n,
            Err(e) => {
                trouble.get_or_insert(told!("{e:#}", e));
                0
            }
        };
        let mut what = vec![];
        if back > 0 || takes == 0 {
            what.push(arrange::count(back, "project"));
        }
        if takes > 0 {
            what.push(arrange::count(takes, "recording"));
        }
        self.status = match trouble {
            Some(e) => said!("Not everything came back   •   {e}", e),
            None => said!("Recovered {what}   •   Save keeps it", what = what.join(" and ")),
        };
        Ok(())
    }
    /// Bring recordings back into the projects that they were made for: one
    /// that is open by now, one that has a file, or else a new one of that name.
    fn takes_home(&mut self) -> Result<usize> {
        let mut left = std::mem::take(&mut self.tape.left);
        let mut count = 0;
        while let Some((_, first)) = left.first() {
            let (file, title) = (first.file.clone(), first.title.clone());
            let same = |j: &(PathBuf, _)| {
                let j: &reels::Journal = &j.1;
                (&j.file, &j.title) == (&file, &title)
            };
            let (mine, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(same);
            left = rest;
            let lanes: usize = mine.iter().map(|j| j.1.lanes.len()).sum();
            let there = match self.tab_of(file.as_deref(), &title) {
                Some(k) => self.tab_show(k),
                None => match file.filter(|p| p.is_file()) {
                    Some(p) => self.open_project(&p),
                    None => self.tab_open(Self::from_session(Session::default(), title)),
                },
            };
            self.tape.left = mine;
            if let Err(e) = there.and_then(|()| self.takes_recover()) {
                // Nothing is lost: all that is left waits on the Takes page.
                self.tape.left.extend(left);
                return Err(e);
            }
            count += lanes;
        }
        Ok(count)
    }
    fn recover(&mut self, lost: &Lost) -> Result<()> {
        let mut next = Self::new(Some(&lost.copy))?;
        next.title = lost.title.clone();
        // Saving goes to the project's own file again, not to the copy.
        next.file = lost.file.clone();
        next.keep.disk = lost.version;
        next.keep.copies.push(lost.copy.clone());
        next.saved = u64::MAX;
        next.panel.copied(next.now.id);
        self.tab_open(next)?;
        self.drop_twins();
        self.journal_note(self.key, lost.clone());
        Ok(())
    }
    pub(super) fn journal_note(&mut self, key: u64, lost: Lost) {
        let j = &mut self.prefs.journal;
        j.work.retain(|w| w.0 != key);
        j.work.push((key, lost));
        self.journal_write();
    }
    /// This project has nothing unsaved any more.
    pub(super) fn journal_forget(&mut self, key: u64) {
        let j = &mut self.prefs.journal;
        if j.work.iter().any(|w| w.0 == key) {
            j.work.retain(|w| w.0 != key);
            self.journal_write();
        }
        self.takes_settled(Some(key));
    }
    fn journal_write(&mut self) {
        if let Err(e) = self.prefs.journal.write() {
            self.status = said!("Recovery notes not written: {e:#}", e);
        }
    }
    /// The program ends as it should.
    pub(super) fn journal_close(&mut self) {
        self.prefs.journal.work.clear();
        self.journal_write();
        self.takes_settled(None);
    }
    /// The copy of this project that would be offered after a crash.
    #[cfg(test)]
    pub(super) fn journal_copy(&self) -> Option<PathBuf> {
        let mut all = self.prefs.journal.work.iter();
        Some(all.find(|w| w.0 == self.key)?.1.copy.clone())
    }
}
