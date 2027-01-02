// SPDX-License-Identifier: GPL-3.0-or-later
//! What saving means for a project that is open: it knows the file it is from,
//! saves over it, asks before it replaces anything it has not written itself,
//! and never calls a copy or a snapshot a save. How a file is replaced without
//! risk is in `session/saving.rs`.
use super::{
    entry::{Ask, Matter},
    *,
};
use session::saving::{backup_of, Expect, Stamp, Step};
use std::fs;

/// What a file is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// The project itself. With `named`, it takes its title from the file.
    Own { named: bool },
    /// A copy that changes nothing about the project.
    Copy,
    /// A self-contained copy that was read back.
    Collected,
}
/// A file that was written, and the state of the project in it.
pub struct Written {
    pub path: PathBuf,
    pub id: u64,
    pub purpose: Purpose,
    pub stamp: Option<Stamp>,
}
/// What to write, and where.
#[derive(Clone)]
struct Next {
    path: PathBuf,
    expect: Expect,
    purpose: Purpose,
}
/// What belongs to one project and its file.
#[derive(Default)]
pub struct Keeping {
    /// The version of the file that was read or written last.
    pub(super) disk: Option<Stamp>,
    /// It has begun with the settings of the program.
    pub(super) settled: bool,
    /// Saving was asked for again while it was going on.
    again: bool,
    /// A file that is written as soon as every plug-in has handed over its
    /// settings, and since when that is waited for.
    next: Option<Next>,
    since: Option<Instant>,
    /// The window closes as soon as background files are written.
    quitting: bool,
    /// Recovery copies of its work that carry another name than its file.
    pub(super) copies: Vec<PathBuf>,
    /// Where saving is to fail.
    #[cfg(test)]
    pub(super) trouble: Option<Step>,
}

pub(super) fn short(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Studio {
    /// A file is being written that others have to wait for. Recovery copies
    /// are none: they never stand in the way.
    pub(super) fn filing(&self) -> bool {
        self.bounce.is_some()
            || self.mastering_busy()
            || self.exchange_writing()
            || self.writes()
            || self.mix.pending.is_some()
    }
    /// The project or a copy of it is being written, or will be in a moment.
    pub(super) fn writes(&self) -> bool {
        self.job.is_some() || self.keep.next.is_some()
    }
    /// Title of the window.
    pub fn window_title(&self) -> String {
        let mark = if self.dirty() { "* " } else { "" };
        told!("{mark}{title} • TrackCraft", mark, title = self.title)
    }
    /// Save over the project's file. One without a file gets a name first.
    pub fn save(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        if self.writes() {
            // Whatever changed meanwhile is saved right after.
            self.keep.again = true;
            self.status = say("Saves what changed since right after this").into();
            return Ok(());
        }
        ensure!(!self.filing(), "Wait for the current file to finish");
        self.release()?;
        self.finish_write();
        let Some(path) = self.file.clone() else {
            return self.save_as();
        };
        let expect = match (self.keep.disk, Stamp::of(&path)) {
            (_, None) => Expect::Nothing,
            (Some(known), Some(now)) if known == now => Expect::Version(known),
            _ => {
                self.ask(Ask {
                    matter: Matter::Overwrite,
                    title: told!("{short} was changed by something else", short = short(&path)),
                    lines: vec![
                        say("It is no longer the version this project was read from or saved as.")
                            .into(),
                        told!(
                            "Overwriting keeps it beside the project as {short}.bak.",
                            short = short(&path)
                        ),
                    ],
                    choices: vec!["Overwrite", "Save under another name", "Cancel"],
                    at: 1,
                });
                return Ok(());
            }
        };
        self.save_to(path, expect, false)
    }
    pub fn save_as(&mut self) -> Result<()> {
        self.save_as_from(self.title.replace('/', "-"))
    }
    /// Ask for a file name, beginning with this one.
    fn save_as_from(&mut self, name: String) -> Result<()> {
        ensure!(!self.live.running, "Stop the performance first");
        ensure!(!self.capturing(), "Stop recording first");
        self.release()?;
        self.finish_write();
        let there = self.save_folder()?;
        let note = told!("Goes to {there}. A full path works too", there = there.display());
        self.enter(entry::What::SaveAs, "Save project as", name, &note);
        Ok(())
    }
    /// Where a name without a folder goes: beside the project's own file.
    pub(super) fn save_folder(&self) -> Result<PathBuf> {
        let own = self.file.as_ref().and_then(|p| p.parent());
        match own.filter(|p| p.is_dir()) {
            Some(p) => Ok(p.to_owned()),
            None => self.place("Skia"),
        }
    }
    /// The name that was typed for the project.
    pub(super) fn save_named(&mut self, text: &str) -> Result<()> {
        ensure!(!self.filing(), "Wait for the current file to finish");
        let mut path = names::any_target(text, || self.save_folder())?;
        if let Ok(real) = fs::canonicalize(&path) {
            path = real;
        }
        if self.file.as_ref() == Some(&path) {
            return self.save();
        }
        ensure!(
            !self.open_elsewhere(&path),
            "{short} is open in another tab. Choose another name",
            short = short(&path)
        );
        if path.symlink_metadata().is_ok() {
            ensure!(path.is_file(), "{short} is not a file", short = short(&path));
            let there = path.parent().unwrap_or(&path).display().to_string();
            self.ask(Ask {
                title: told!("Replace {short}?", short = short(&path)),
                lines: vec![
                    told!("There is a project of this name in {there}.", there),
                    told!("It is kept beside the new one as {short}.bak.", short = short(&path)),
                ],
                matter: Matter::Replace(path),
                choices: vec!["Replace", "Choose another name"],
                at: 1,
            });
            return Ok(());
        }
        self.save_to(path, Expect::Nothing, true)
    }
    fn save_to(&mut self, path: PathBuf, expect: Expect, named: bool) -> Result<()> {
        self.status = said!("Saving {short}…", short = short(&path));
        self.write_soon(Next {
            path,
            expect,
            purpose: Purpose::Own { named },
        });
        Ok(())
    }
    /// Write a file once plug-ins have said what they have not told yet. The
    /// window goes on meanwhile.
    fn write_soon(&mut self, next: Next) {
        self.keep.next = Some(next);
        self.write_waiting();
    }
    fn write_waiting(&mut self) {
        let Some(next) = self.keep.next.take() else {
            return;
        };
        let mut since = self.keep.since;
        let ready = self.hosted_ready(&mut since);
        self.keep.since = since;
        if !ready {
            self.keep.next = Some(next);
            return;
        }
        let Next {
            path,
            expect,
            purpose,
        } = next;
        let (s, id) = (self.with_splits(self.truth().clone()), self.now.id);
        if purpose == Purpose::Copy {
            self.job = Some(std::thread::spawn(move || {
                s.save(&path, false)?;
                Ok(Written {
                    path,
                    id,
                    purpose,
                    stamp: None,
                })
            }));
            return;
        }
        #[cfg(test)]
        let trouble = self.keep.trouble;
        #[cfg(not(test))]
        let trouble = None::<Step>;
        self.job = Some(std::thread::spawn(move || {
            let watch = |s: Step| match trouble {
                Some(t) if t == s => Err(std::io::Error::from_raw_os_error(28)),
                _ => Ok(()),
            };
            let stamp = s.save_over(&path, expect, &watch)?;
            Ok(Written {
                path,
                id,
                purpose,
                stamp: Some(stamp),
            })
        }));
    }
    /// A copy under a new name. The project keeps its file and its changes.
    pub fn save_copy(&mut self) -> Result<()> {
        ensure!(!self.filing(), "Wait for the current file to finish");
        self.finish_write();
        let path = self.next_file()?;
        self.status = say("Saving a copy…").into();
        self.write_soon(Next {
            path,
            expect: Expect::Nothing,
            purpose: Purpose::Copy,
        });
        Ok(())
    }
    /// The version that saving replaced last, in a tab of its own.
    pub fn open_backup(&mut self) -> Result<()> {
        let file = self
            .file
            .as_ref()
            .context("This project is in no file yet")?;
        let path = backup_of(file);
        ensure!(path.is_file(), "It was saved only once, so there is none");
        let mut next = Self::from_session(Session::open(&path)?, String::new());
        next.title = told!("{title} before", title = self.title);
        next.saved = u64::MAX;
        self.tab_open(next)?;
        self.status = say("The version before the last save   •   Save gives it a name").into();
        Ok(())
    }
    pub(super) fn no_backup(&self) -> Option<&'static str> {
        let there = self.file.as_ref().is_some_and(|p| backup_of(p).is_file());
        (!there).then_some("There is no version before the last save")
    }
    /// Look after the file being written.
    pub(super) fn save_tick(&mut self) -> Result<()> {
        self.write_waiting();
        if self.keep.quitting && !self.busy() {
            self.keep.quitting = false;
            self.quit()?;
        }
        if !self.dirty() {
            self.journal_forget(self.key);
        }
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return Ok(());
        }
        let done = self.job.take().unwrap().join();
        let done = done.unwrap_or_else(|_| Err(anyhow!("The writer stopped")));
        let again = std::mem::take(&mut self.keep.again);
        let w = match done {
            Ok(w) => w,
            Err(e) => {
                // Too important for the status line alone.
                self.status = said!("{e:#}", e);
                let why = told!("{e:#}", e);
                let mut lines: Vec<String> = vec![];
                for word in why.split(' ') {
                    match lines.last_mut().filter(|l| l.len() + word.len() < 64) {
                        Some(l) => *l += &format!(" {word}"),
                        None => lines.push(word.into()),
                    }
                }
                lines.truncate(4);
                self.ask(Ask {
                    matter: Matter::Unsaved,
                    title: told!("{title} was not saved", title = self.title),
                    lines,
                    choices: vec!["Save under another name", "Try again", "Cancel"],
                    at: 0,
                });
                return Ok(());
            }
        };
        match w.purpose {
            Purpose::Copy => {
                self.status = said!("Copy saved   •   {path}", path = w.path.display());
                return if again { self.save() } else { Ok(()) };
            }
            Purpose::Own { named } => {
                if named {
                    self.title = projects::stem(&w.path);
                }
                self.status = said!("Saved   •   {path}", path = w.path.display());
            }
            // The file to give away. What goes on belongs in the project's own.
            Purpose::Collected if self.file.is_some() => {
                self.remember(&w.path);
                return if again { self.save() } else { Ok(()) };
            }
            Purpose::Collected => self.title = projects::stem(&w.path),
        }
        self.keep.disk = w.stamp.or_else(|| Stamp::of(&w.path));
        self.saved = w.id;
        self.wrote(&w.path);
        self.copies_named();
        if again && self.dirty() {
            self.save()?;
        }
        Ok(())
    }
    /// Whether a question or a name stands between a project and its file.
    pub(super) fn save_waits(&self) -> bool {
        let asks = self.desk.ask.as_ref().is_some_and(|a| {
            matches!(
                a.matter,
                Matter::Replace(_) | Matter::Overwrite | Matter::Unsaved
            )
        });
        let names = self.desk.entry.as_ref();
        asks || names.is_some_and(|e| e.what == entry::What::SaveAs)
    }
    pub(super) fn save_answer(&mut self, matter: &Matter, n: usize) -> Result<()> {
        match (matter, n) {
            (Matter::Replace(path), 0) => self.save_to(path.clone(), Expect::Anything, true),
            (Matter::Overwrite, 0) => {
                let path = self.file.clone().context("The project has no file")?;
                self.save_to(path, Expect::Anything, false)
            }
            // The name that was typed is there to be changed.
            (Matter::Replace(path), _) => self.save_as_from(projects::stem(path)),
            (Matter::Overwrite, 1) | (Matter::Unsaved, 0) => self.save_as(),
            (Matter::Unsaved, 1) => self.save(),
            _ => {
                self.status = say("Not saved").into();
                Ok(())
            }
        }
    }
    /// Close as soon as nothing is being written.
    pub(super) fn quit_soon(&mut self) {
        self.keep.quitting = true;
        self.status = say("Closes as soon as the file is written").into();
    }
}

#[cfg(test)]
#[path = "saving_tests.rs"]
mod tests;
