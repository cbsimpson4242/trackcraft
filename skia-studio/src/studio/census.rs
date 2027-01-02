// SPDX-License-Identifier: GPL-3.0-or-later
//! The plug-ins of this computer as lists: those that work, those that do not,
//! and the folders they come from. They are looked for in the background, once
//! somebody has agreed to run them all.
use super::{lists::Scope, *};
use crate::{
    audio::plugins::{
        census::{Census, Entry as File, Found, Kind, Look},
        twice::Prefer,
    },
    studio::palette::{Entry, Pick},
};
use std::path::Path;

#[derive(Default)]
pub(super) struct Known {
    look: Option<Look>,
    /// Somebody waits for what comes of it.
    asked: bool,
    /// The question whether to run them all was put.
    warned: bool,
    pub(super) list: std::cell::OnceCell<Census>,
}
impl Known {
    pub fn looking(&self) -> bool {
        self.look.is_some()
    }
}

const WARNING: &str = "Each plug-in is run once, with your permissions";

/// How many of something there are, in words.
fn plugs(n: usize) -> String {
    arrange::count(n, "plug-in")
}
fn line(parts: &[&str]) -> String {
    let some: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    some.join("   •   ")
}

impl Studio {
    pub(super) fn census(&self) -> &Census {
        self.hosted.census.list.get_or_init(Census::load)
    }
    /// The program has started. Whatever is new is found in the background, if
    /// the user has agreed to that.
    pub fn look_for_plugins(&mut self) {
        let c = self.census();
        if c.agreed && c.at_start {
            self.hosted.census.look = Look::start(None).ok();
        }
    }
    pub(super) fn plugs_tick(&mut self) {
        if !self.hosted.census.look.as_ref().is_some_and(Look::is_over) {
            return;
        }
        let look = self.hosted.census.look.take().expect("just seen");
        let asked = std::mem::take(&mut self.hosted.census.asked);
        let before = self.census().usable().count();
        match look.end() {
            Ok(now) => {
                let (well, ill) = (now.usable().count(), now.troubled().count());
                let ill = match ill {
                    0 => String::new(),
                    n => told!("{n} more do not work", n),
                };
                if asked {
                    self.status = line(&[&told!("{plugs} here", plugs = plugs(well)), &ill]).into();
                } else if well > before {
                    self.status = said!("{plugs} new here", plugs = plugs(well - before));
                }
                self.hosted.census.list = now.into();
            }
            Err(e) if asked => self.status = said!("{e:#}", e),
            Err(_) => {}
        }
    }
    /// Begin to look, or say how far that is.
    fn plugs_look(&mut self, again: Option<PathBuf>) -> Result<()> {
        if let Some(look) = &self.hosted.census.look {
            let (done, all) = look.progress();
            self.hosted.census.asked = true;
            self.status = said!("Looking for plug-ins   •   {done} of {all} files done", done, all);
            ensure!(again.is_none(), "Wait for the search to end first");
            return Ok(());
        }
        self.status = match &again {
            Some(path) => said!("Trying {path} again", path = path.display()),
            None => say("Looking for plug-ins   •   The list has them when this is done").into(),
        };
        self.hosted.census.look = Some(Look::start(again)?);
        self.hosted.census.asked = true;
        Ok(())
    }
    fn plugs_agree(&mut self) -> Result<()> {
        let now = Census::change(|c| {
            c.agreed = true;
            Ok(())
        })?;
        self.hosted.census.list = now.into();
        self.plugs_look(None)
    }
    pub(super) fn plugs_look_now(&mut self) -> Result<()> {
        if self.census().agreed {
            return self.plugs_look(None);
        }
        if std::mem::replace(&mut self.hosted.census.warned, true) {
            return self.plugs_agree();
        }
        self.status = said!("{WARNING}   •   Do this again if you trust them all", WARNING);
        Ok(())
    }
    pub(super) fn plugs_at_start(&mut self) -> Result<()> {
        let turned = Census::change(|c| {
            c.at_start = !c.at_start;
            Ok(())
        });
        let now = match turned {
            Ok(now) => now,
            Err(e) => {
                self.status = said!("This choice cannot be kept: {e:#}", e);
                return Ok(());
            }
        };
        self.status = match (now.at_start, now.agreed) {
            (true, true) => "New plug-ins are looked for whenever the program starts",
            (true, false) => "New plug-ins are looked for at each start, after the first time",
            _ => "Plug-ins are only looked for when you ask for it",
        }
        .into();
        self.hosted.census.list = now.into();
        Ok(())
    }
    /// Which format is offered of a plug-in that is here in two: both, or the
    /// one or the other.
    pub(super) fn plugs_format(&mut self) -> Result<()> {
        let turned = Census::change(|c| {
            c.prefer = c.prefer.next();
            Ok(())
        });
        let now = match turned {
            Ok(now) => now,
            Err(e) => {
                self.status = said!("This choice cannot be kept: {e:#}", e);
                return Ok(());
            }
        };
        let left = now.usable().count() - now.offered().count();
        self.status = match now.prefer {
            Prefer::Both => say("A plug-in in two formats is listed twice").into(),
            p => said!(
                "{what} where a plug-in has two formats   •   {plugs} left out of the list",
                what = p.name(),
                plugs = plugs(left)
            ),
        };
        self.hosted.census.list = now.into();
        Ok(())
    }
    pub(super) fn plugs_list(&mut self) -> Result<()> {
        self.show_list(Scope::Plugins)
    }
    pub(super) fn plugs_troubles(&mut self) -> Result<()> {
        self.show_list(Scope::PluginTroubles)
    }
    /// Why there is nothing to list.
    pub(super) fn plugs_well(&self) -> Option<&'static str> {
        let none = self.census().troubled().next().is_none();
        none.then_some("Nothing is wrong with any plug-in that was looked at")
    }
    pub(super) fn plugs_folders(&mut self) -> Result<()> {
        self.show_list(Scope::PluginFolders)
    }
    pub(super) fn plugs_type_folder(&mut self) -> Result<()> {
        self.plugin_folder_open()
    }
    pub(super) fn plugs_add_folder(&mut self, path: &Path) -> Result<()> {
        let now = Census::add_folder(path)?;
        let agreed = now.agreed;
        self.hosted.census.list = now.into();
        // One that is on its way does not know of it yet.
        self.hosted.census.look = None;
        if agreed {
            self.plugs_look(None)?;
        }
        self.status = match agreed {
            true => said!("Looking for plug-ins in {path}", path = path.display()),
            false => said!("Plug-ins in {path} can be found now", path = path.display()),
        };
        Ok(())
    }

    pub(super) fn plugs_entries(&self, scope: Scope, why: Option<&'static str>) -> Vec<Entry> {
        let entry = |n: usize, name: String, category: String, about: String| Entry {
            name,
            category,
            about,
            keys: String::new(),
            why: None,
            pick: Pick::Listed(scope, n),
        };
        let c = self.census();
        let place = |f: &File| f.path().display().to_string();
        let mut out = vec![];
        match scope {
            Scope::Plugins => {
                let notes = self.plays_notes(self.sound_owner());
                for (n, (file, p)) in c.offered().enumerate() {
                    let kind = told!("{format} {kind}", format = file.format(), kind = p.kind.name());
                    let window = if p.editor { "Own window" } else { "No window" };
                    let about = line(&[&p.maker, say(window), &place(file)]);
                    let mut e = entry(n, p.name.clone(), kind, about);
                    let mute = p.kind != Kind::Effect && !notes;
                    e.why = why.or(mute.then_some("This channel plays no notes"));
                    out.push(e);
                }
                let mut more = |name: &'static str, about: String| {
                    out.push(entry(
                        out.len(),
                        say(name).into(),
                        say("Plug-ins").into(),
                        about,
                    ));
                };
                more(LOOK, say(WARNING).into());
                more(FOLDERS, say("Where they are looked for").into());
                let now = match (c.prefer, c.usable().count() - c.offered().count()) {
                    (Prefer::Both, _) => told!("Show both   •   {doubled} of them", doubled = c.doubled()),
                    (p, n) => told!("{what} where there is a choice   •   {n} left out", what = p.name(), n),
                };
                if c.prefer != Prefer::Both || c.doubled() > 0 {
                    more(FORMATS, now);
                }
                match c.troubled().count() {
                    0 => {}
                    1 => more(TROUBLES, say("One, with the reason").into()),
                    n => more(TROUBLES, told!("{n}, with the reasons", n)),
                }
            }
            Scope::PluginTroubles => {
                for (n, (file, p)) in c.troubled().enumerate() {
                    let how = if p.blocked { "blocked" } else { "not usable" };
                    let how = told!("{format} {how}", format = file.format(), how);
                    let about = line(&[&p.problem, &p.maker, &place(file)]);
                    let mut e = entry(n, p.name.clone(), how, about);
                    e.why = self.plugs_busy();
                    out.push(e);
                }
            }
            _ => {
                for (n, path) in c.folders.iter().enumerate() {
                    let name = path.display().to_string();
                    let there = match path.is_dir() {
                        true => "Its plug-ins leave the list with it, not the disk",
                        false => "It is not there now",
                    };
                    out.push(entry(n, name, say("Folder").into(), say(there).into()));
                }
                let new = entry(
                    out.len(),
                    say(ADD).into(),
                    say("Plug-ins").into(),
                    say("The usual places for CLAP and VST3 are always looked at").into(),
                );
                out.push(new);
            }
        }
        out
    }
    fn plugs_busy(&self) -> Option<&'static str> {
        let busy = self.hosted.census.looking();
        busy.then_some("Wait for the search to end first")
    }
    pub(super) fn plugs_run(&mut self, scope: Scope, n: usize, name: &str) -> Result<()> {
        const GONE: &str = "This is no longer available";
        let pick = |mut all: Box<dyn Iterator<Item = (&File, &Found)> + '_>| {
            let found = all.nth(n).filter(|x| x.1.name == name);
            found.map(|(f, p)| (f.path().to_path_buf(), p.clone()))
        };
        match (scope, name) {
            (Scope::Plugins, LOOK) if n >= self.census().offered().count() => self.plugs_agree(),
            (Scope::Plugins, FOLDERS) if n >= self.census().offered().count() => {
                self.plugs_folders()
            }
            (Scope::Plugins, TROUBLES) if n >= self.census().offered().count() => {
                self.plugs_troubles()
            }
            (Scope::Plugins, FORMATS) if n >= self.census().offered().count() => {
                self.plugs_format()?;
                self.plugs_list()
            }
            (Scope::Plugins, _) => {
                let (path, p) = pick(Box::new(self.census().offered())).context(GONE)?;
                self.plugin_add_found(path, p.id)?;
                self.status = said!("Adding {name} to {sound_channel}", name = known(name), sound_channel = self.sound_channel());
                Ok(())
            }
            (Scope::PluginTroubles, _) => {
                let (path, _) = pick(Box::new(self.census().troubled())).context(GONE)?;
                self.plugs_look(Some(path))
            }
            (_, ADD) => self.plugs_type_folder(),
            _ => {
                let folder = self.census().folders.get(n).context(GONE)?.clone();
                ensure!(folder.display().to_string() == name, GONE);
                // Whatever is being looked at may be in it.
                self.hosted.census.look = None;
                self.hosted.census.list = Census::remove_folder(&folder)?.into();
                self.status = said!("Plug-ins are no longer looked for in {name}", name = known(name));
                Ok(())
            }
        }
    }
}
const LOOK: &str = "Look for plug-ins now";
const FOLDERS: &str = "Folders with plug-ins…";
const FORMATS: &str = "Plug-ins in two formats";
const TROUBLES: &str = "Plug-ins that do not work…";
const ADD: &str = "Add a folder…";

#[cfg(test)]
#[path = "census_tests.rs"]
mod tests;
