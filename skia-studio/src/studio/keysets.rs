// SPDX-License-Identifier: GPL-3.0-or-later
//! Sets of shortcuts, as the user meets them: a list with every set and what can
//! be done with the one in use, commands for the same, and their questions. How
//! they are kept is in `keymap/sets.rs`.
use super::{
    commands::{index, registry, Context, Rows, Run},
    entry::{Ask, Matter, What},
    keymap::sets::{NAMELESS, PROGRAM},
    lists::Scope,
    palette::{Entry, Pick},
    *,
};
use crate::lang::Context as _;

/// What the list offers below the sets.
const DEEDS: [&str; 6] = [
    "keyset.save",
    "keyset.copy",
    "keyset.rename",
    "keyset.delete",
    "keyset.write",
    "keyset.read",
];
/// What a text is typed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    Save,
    Rename,
    Write,
    Read,
}

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    fn named(a: &Studio) -> Option<&'static str> {
        a.desk.map.set().is_none().then_some(NAMELESS)
    }
    r.section("Shortcut sets", Context::Global, 0);
    r.add("keyset.list", &[], "Shortcut sets", "Choose a set of shortcuts, or save, rename, write and read one", Call(Studio::keysets_show));
    r.add("keyset.save", &[], "Save shortcuts as a set", "Keep the shortcuts in use under a name. The set then follows every change", Call(|a| a.keysets_ask(Text::Save)));
    r.add("keyset.copy", &[], "Duplicate shortcut set", "Make another set of the shortcuts in use, and go on with that", Call(Studio::keysets_copy));
    r.add("keyset.rename", &[], "Rename shortcut set", "Give the set in use another name", Call(|a| a.keysets_ask(Text::Rename))).when(named);
    r.add("keyset.delete", &[], "Delete shortcut set", "Remove the set in use, and go back to the shortcuts of the program", Call(Studio::keysets_delete)).when(named);
    r.add("keyset.write", &[], "Write shortcut set to a file", "Save the shortcuts in use as a text file that can be read elsewhere", Call(|a| a.keysets_ask(Text::Write)));
    r.add("keyset.read", &[], "Read shortcut set from a file", "Check a file with shortcuts, add it as a set and use it", Call(|a| a.keysets_ask(Text::Read)));
    r.add("keyset.program", &[], "Shortcuts of the program", "Use the keys that the program came with. Your own stay as a set", Call(|a| a.keysets_use(None)));
}

impl Studio {
    pub(super) fn keysets_show(&mut self) -> Result<()> {
        self.desk.map.sets_again();
        self.show_list(Scope::KeySets)
    }
    pub(super) fn keysets_entries(&self) -> Vec<Entry> {
        let map = &self.desk.map;
        let row = |n: usize, name: &str, category: &str, about: String| Entry {
            name: name.into(),
            category: known(category).words().into(),
            about,
            keys: String::new(),
            why: None,
            pick: Pick::Listed(Scope::KeySets, n),
        };
        let now = |on: bool, about: String| match on {
            true => told!("In use now   •   {about}", about),
            false => about,
        };
        let plain = map.set().is_none() && map.changes() == 0;
        let first = now(plain, say("What every key was at first").into());
        let mut out = vec![row(0, say(PROGRAM), "Program", first)];
        for (name, n) in map.sets() {
            let on = map.set() == Some(name);
            let about = told!("{what} with other keys", what = arrange::count(n, "action"));
            out.push(row(out.len(), name, "Set", now(on, about)));
        }
        for id in DEEDS {
            let i = index(id);
            let c = &registry().list[i];
            let mut e = row(out.len(), &c.name.text(), c.category, c.about.to_string());
            e.why = self.blocked_in(i, &self.layers_below());
            out.push(e);
        }
        out
    }
    /// The set in use.
    pub(super) fn keysets_start(&self) -> usize {
        let map = &self.desk.map;
        let at = map.sets().iter().position(|s| Some(s.0) == map.set());
        at.map_or(0, |i| i + 1)
    }
    pub(super) fn keysets_run(&mut self, n: usize, name: &str) -> Result<()> {
        let gone = "This is no longer available";
        let sets: Vec<String> = self.desk.map.sets().iter().map(|s| s.0.into()).collect();
        match n.checked_sub(1) {
            None => self.keysets_use(None),
            Some(k) if k < sets.len() => {
                ensure!(sets[k] == name, gone);
                self.keysets_use(Some(name))
            }
            Some(k) => {
                let id = DEEDS.get(k - sets.len()).context(gone)?;
                self.perform(index(id))
            }
        }
    }
    fn keysets_use(&mut self, name: Option<&str>) -> Result<()> {
        let kept = self.desk.map.use_set(name)?;
        self.status = said!("Shortcuts: {set_name}{kept_as}", set_name = self.desk.map.set_name(), kept_as = kept_as(kept));
        Ok(())
    }
    fn keysets_copy(&mut self) -> Result<()> {
        self.desk.map.sets_again();
        let like = self.desk.map.set().unwrap_or("Own keys").to_string();
        let name = self.desk.map.free_name(&like);
        self.desk.map.save_set(&name)?;
        self.status = said!("Shortcuts: {name}   •   Its keys can change without the others", name);
        Ok(())
    }
    fn keysets_ask(&mut self, what: Text) -> Result<()> {
        self.release()?;
        self.desk.map.sets_again();
        (self.desk.palette, self.desk.editor) = (None, None);
        let set = self.desk.map.set().map(String::from);
        let file = || -> String {
            let name = set.as_deref().unwrap_or("Shortcuts");
            let fine = |c: char| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' };
            let name: String = name.chars().map(fine).collect();
            let path = panels::folder("Skia").map(|f| f.join(format!("{name}.keys.txt")));
            path.map_or(String::new(), |p| p.display().to_string())
        };
        let (title, text, note) = match what {
            Text::Save => (
                "Name of the set of shortcuts",
                self.desk.map.free_name("Own keys"),
                "Enter keeps the shortcuts in use under this name, Esc cancels",
            ),
            Text::Rename => (
                "New name of the set of shortcuts",
                set.context(NAMELESS)?,
                "Enter renames the set, Esc cancels",
            ),
            Text::Write => (
                "Write the shortcuts to this file",
                file(),
                "Enter writes a text file, Esc cancels",
            ),
            Text::Read => (
                "Read shortcuts from this file",
                panels::folder("Skia").map_or(String::new(), |p| told!("{what}/", what = p.display())),
                "Enter checks the file and uses its shortcuts, Esc cancels",
            ),
        };
        self.enter(What::KeySet(what), title, text, note);
        if let Some(e) = self.desk.entry.as_mut().filter(|_| what == Text::Read) {
            // The name of a file goes behind the folder.
            e.fresh = false;
        }
        Ok(())
    }
    pub(super) fn keysets_typed(&mut self, what: Text, text: &str) -> Result<()> {
        let map = &mut self.desk.map;
        self.status = match what {
            Text::Save => {
                map.save_set(text)?;
                said!("Shortcuts are kept as {set_name}", set_name = map.set_name())
            }
            Text::Rename => {
                map.rename_set(text)?;
                said!("The set is called {set_name} now", set_name = map.set_name())
            }
            Text::Write => {
                let path = keysets_path(text)?;
                map.write_set(&path)?;
                said!("Shortcuts written   •   {path}", path = path.display())
            }
            Text::Read => {
                let (set, kept) = map.read_set(&keysets_path(text)?)?;
                let left = match set.left {
                    0 => String::new(),
                    n => told!(
                        "   •   {what} that this version does not know left out",
                        what = arrange::count(n, "action")
                    ),
                };
                said!("Shortcuts: {name}{left}{kept_as}", name = set.name, left, kept_as = kept_as(kept))
            }
        };
        Ok(())
    }
    fn keysets_delete(&mut self) -> Result<()> {
        let name = self.desk.map.set().context(NAMELESS)?.to_string();
        self.ask(Ask {
            matter: Matter::KeySet(name.clone()),
            title: told!("Delete the shortcuts {name}?", name),
            lines: vec![
                say("This cannot be undone. A file that was written of them stays.").into(),
                say("The shortcuts of the program are used from then on.").into(),
            ],
            choices: vec!["Delete", "Cancel"],
            at: 1,
        });
        Ok(())
    }
    pub(super) fn keysets_answer(&mut self, name: &str, n: usize) -> Result<()> {
        if n != 0 {
            self.status = say("Cancelled").into();
            return Ok(());
        }
        ensure!(self.desk.map.set() == Some(name), "Another set is in use now");
        let name = self.desk.map.delete_set()?;
        self.status = said!("{name} deleted   •   Shortcuts: {PROGRAM}", name, PROGRAM);
        Ok(())
    }
}
fn kept_as(name: Option<String>) -> String {
    name.map_or(String::new(), |n| told!("   •   Yours are kept as {n}", n))
}
fn keysets_path(text: &str) -> Result<PathBuf> {
    ensure!(!text.is_empty(), "Type a file first");
    let path = names::expand(text)?;
    ensure!(path.is_absolute(), "Type the whole path of the file");
    Ok(path)
}

#[cfg(test)]
#[path = "keysets_tests.rs"]
mod tests;
