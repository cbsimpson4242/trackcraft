// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the files go that leave the program: exports, stems, bounces, files
//! for other programs and MIDI files. They start in the user's own music folder,
//! which the desktop names in a file of its own. Whoever has files in the
//! folders of the program from earlier times keeps them there. A folder can be
//! chosen for all of them, and for each sort, which then remembers it. The choice
//! that was made last counts.
//!
//! No file is ever written over by itself. Where a name is taken somebody is
//! asked, and even then the new file gets a free name first. It takes the place
//! of the old one only once it is whole.
use crate::bridge::Tool;
use super::{
    entry::{Ask, Matter, What},
    lists::Scope,
    panels::tool,
    *,
};
use crate::audio::mastering::{
    names::{plan, Facts, Scheme},
    Spec,
};
use session::saving::Stamp;
use std::{collections::BTreeMap, ffi::OsStr, fs, os::unix::ffi::OsStrExt};

/// What is said beside a name that could not stay as it was asked for.
pub(super) const MENDED: &str = "changed for the disk";

/// Names of files while nobody has chosen others.
pub(super) const USUAL: &str = "{project} {track} {take}";

/// What can have a folder of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Songs,
    Stems,
    Bounces,
    Exchange,
    Midi,
}
impl Sort {
    pub const ALL: [Self; 5] = [Self::Songs, Self::Stems, Self::Bounces, Self::Exchange, Self::Midi];
    /// What the settings call it. Never changed.
    fn id(self) -> &'static str {
        match self {
            Self::Songs => "songs",
            Self::Stems => "stems",
            Self::Bounces => "bounces",
            Self::Exchange => "exchange",
            Self::Midi => "midi",
        }
    }
    /// As in "Folder for stems".
    pub fn name(self) -> &'static str {
        match self {
            Self::Songs => "exports",
            Self::Stems => "stems",
            Self::Bounces => "bounces",
            Self::Exchange => "files for other programs",
            Self::Midi => "MIDI files",
        }
    }
    /// Shown in the empty search field of the list of folders.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Songs => "Folder for exports   •   Enter opens one, or takes it",
            Self::Stems => "Folder for stems   •   Enter opens one, or takes it",
            Self::Bounces => "Folder for bounces   •   Enter opens one, or takes it",
            Self::Exchange => "Folder for other programs   •   Enter opens one, or takes it",
            Self::Midi => "Folder for MIDI files   •   Enter opens one, or takes it",
        }
    }
    /// The folder of the program where these went before.
    fn old(self) -> &'static str {
        match self {
            Self::Bounces => "Bounces",
            _ => "Skia",
        }
    }
}
/// Settings of the program.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Folders {
    /// For every sort that has none of its own.
    all: Option<PathBuf>,
    /// By the name of the sort. That of bounces stands in their settings.
    own: BTreeMap<String, PathBuf>,
    /// Folders of the program that had files in them when it first looked, so
    /// they stay in use. None before that.
    old: Option<Vec<String>>,
}
impl Folders {
    /// What a file of settings says that is no whole path is left out.
    pub fn check(&mut self) {
        self.all.take_if(|p| !p.is_absolute());
        self.own.retain(|_, p| p.is_absolute());
    }
}
/// A file that takes the place of another once it is there.
struct Over {
    from: PathBuf,
    to: PathBuf,
    /// The one that somebody agreed to lose.
    was: Option<Stamp>,
}
/// What an export does once the names are settled.
type Next = Box<dyn FnOnce(&mut Studio) -> Result<()>>;
/// What is under way. It belongs to the program and goes from tab to tab.
#[derive(Default)]
pub struct Filing {
    /// The user's own music folder.
    music: Option<PathBuf>,
    /// What goes on once somebody has said what to do about a name.
    again: Option<Next>,
    /// True to replace what is there, false for a number behind the name.
    answer: Option<bool>,
    over: Vec<Over>,
    /// Files whose names had to be changed for the disk.
    mended: Vec<PathBuf>,
    /// The folder that the list of folders shows, and what it is chosen for.
    at: Option<PathBuf>,
}

/// The music folder that a desktop's file about user folders names. Each line
/// gives one: a whole path, or one below the home folder that begins with
/// `$HOME/`. The home folder itself means that there is none.
fn music_of(text: &[u8], home: &Path) -> Option<PathBuf> {
    let mut found = None;
    for line in text.split(|b| *b == b'\n') {
        let line = line.trim_ascii();
        let Some(value) = line.strip_prefix(b"XDG_MUSIC_DIR") else {
            continue;
        };
        let value = value.trim_ascii_start().strip_prefix(b"=");
        let Some(value) = value.and_then(|v| v.trim_ascii_start().strip_prefix(b"\"")) else {
            continue;
        };
        let (mut path, mut signs, mut closed) = (vec![], value.iter(), false);
        while let Some(c) = signs.next() {
            match c {
                b'"' => {
                    closed = true;
                    break;
                }
                b'\\' => path.extend(signs.next()),
                c => path.push(*c),
            }
        }
        // A folder can have any name, also one that is no proper text.
        let of = |b: &[u8]| PathBuf::from(OsStr::from_bytes(b));
        let whole = match path.strip_prefix(b"$HOME") {
            Some([]) => home.to_owned(),
            Some([b'/', rest @ ..]) => home.join(of(rest).strip_prefix("/").unwrap_or(&of(rest))),
            _ => of(&path),
        };
        // The last line counts, as it does for a shell that reads the file.
        if closed && whole.is_absolute() && !path.contains(&0) {
            found = Some(whole);
        }
    }
    let same = |p: &PathBuf| p.components().ne(home.components());
    found.filter(same)
}
/// Whether a folder holds something that an export or a bounce has made.
fn in_use(dir: &Path) -> bool {
    const FILES: [&str; 12] = [
        "wav", "aif", "aiff", "aifc", "flac", "mp3", "ogg", "opus", "m4a", "mid", "dawproject", "md",
    ];
    const FOLDERS: [&str; 5] = ["stems", "types", "clips", "parts", "project"];
    let made = |p: PathBuf| {
        let end = p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        let all = if p.is_dir() { &FOLDERS[..] } else { &FILES[..] };
        all.contains(&end.as_str())
    };
    fs::read_dir(dir).into_iter().flatten().flatten().any(|e| made(e.path()))
}
/// A path with the home folder said in one sign.
pub(super) fn at_home(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let rest = home.filter(|h| h.is_absolute()).and_then(|h| path.strip_prefix(h).ok());
    match rest {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
/// A text with at most so many letters: what is too much goes out of the middle.
pub fn middle(text: &str, most: usize) -> String {
    let all: Vec<char> = text.chars().collect();
    if all.len() <= most {
        return text.into();
    }
    // The end says more than the beginning.
    let (a, b) = ((most - 1) / 3, (most - 1).div_ceil(3) * 2);
    let b = b.min(most - 1 - a);
    let (head, tail) = (&all[..a], &all[all.len() - b..]);
    head.iter().chain(['…'].iter()).chain(tail).collect()
}
/// The first name with a number that nothing has, behind what stands there.
fn free(path: &Path, others: &[PathBuf]) -> Result<PathBuf> {
    let name = path.file_name().context("There is no name")?.to_string_lossy().into_owned();
    // "Song.click.wav" ends in both.
    let cut = name.find(".click.").or_else(|| name.rfind('.')).unwrap_or(name.len());
    let (stem, end) = name.split_at(cut);
    for n in 2..100_000 {
        let next = path.with_file_name(format!("{stem} {n}{end}"));
        if next.symlink_metadata().is_err() && !others.contains(&next) {
            return Ok(next);
        }
    }
    anyhow::bail!("Every name like {name} is taken. Choose other names")
}

impl Studio {
    /// Ask the desktop for the user's music folder. `config` is where programs
    /// keep their settings.
    pub fn find_music(&mut self, config: Option<&Path>, home: Option<&Path>) {
        let (Some(config), Some(home)) = (config, home) else {
            return;
        };
        let file = config.join("user-dirs.dirs");
        let small = file.metadata().is_ok_and(|m| m.is_file() && m.len() < 1 << 20);
        let text = small.then(|| fs::read(&file).ok()).flatten().unwrap_or_default();
        let found = music_of(&text, home);
        // One on a disk that is not there helps nobody.
        let near = |p: &PathBuf| p.is_dir() || p.parent().is_some_and(|d| d.is_dir()) && !p.exists();
        self.shelf.filing.music = found.filter(near);
        if self.shelf.settings.targets.old.is_none() {
            let root = match &self.shelf.root {
                Some(root) => root.clone(),
                None => home.join("Music/TrackCraft"),
            };
            let old = ["Skia", "Bounces"].into_iter().filter(|n| in_use(&root.join(n)));
            self.shelf.settings.targets.old = Some(old.map(String::from).collect());
            self.keep_settings();
        }
    }
    fn folder_own(&self, sort: Sort) -> Option<&PathBuf> {
        match sort {
            Sort::Bounces => self.shelf.settings.bounce.folder.as_ref(),
            _ => self.shelf.settings.targets.own.get(sort.id()),
        }
    }
    /// The folder of a sort that nobody has chosen one for.
    fn folder_usual(&self, sort: Sort) -> Result<PathBuf> {
        let set = &self.shelf.settings.targets;
        let old = set.old.iter().flatten().any(|n| n == sort.old());
        match &self.shelf.filing.music {
            Some(dir) if !old => {
                fs::create_dir_all(dir).with_context(|| format!("No folder {}", dir.display()))?;
                Ok(dir.clone())
            }
            _ => self.place(sort.old()),
        }
    }
    /// Where files of a sort go.
    pub(super) fn folder_for(&self, sort: Sort) -> Result<PathBuf> {
        let chosen = self.folder_own(sort).or(self.shelf.settings.targets.all.as_ref());
        let Some(dir) = chosen else {
            return self.folder_usual(sort);
        };
        ensure!(
            dir.is_dir(),
            "The folder {} is not there any more. Choose another one",
            middle(&at_home(dir), 60)
        );
        Ok(dir.clone())
    }
    /// For a control: the folder, and whether somebody chose it.
    pub(super) fn folder_tool(
        &self,
        group: &'static str,
        label: &str,
        sort: Option<Sort>,
    ) -> Tool {
        let sort = sort.unwrap_or(Sort::Songs);
        let own = self.folder_own(sort).or(self.shelf.settings.targets.all.as_ref());
        let usual = || self.folder_usual(sort).map_or(String::new(), |p| at_home(&p));
        tool(group, label, own.map_or_else(usual, |p| at_home(p)), own.is_some())
    }
    /// The same for all files at once, with the text for their names.
    pub(super) fn files_tool(&self, group: &'static str, label: &str) -> Tool {
        let own = Sort::ALL.iter().any(|s| self.folder_own(*s).is_some());
        let all = self.folder_tool(group, label, None);
        let names = match self.shelf.settings.export.files.trim() {
            "" => USUAL,
            text => text,
        };
        let value = if own { "Several folders".into() } else { format!("{}/{names}", all.value) };
        Tool {
            value,
            active: own || self.shelf.settings.targets.all.is_some(),
            ..all
        }
    }
    /// Take a folder for one sort, or for all. None goes back to the usual one.
    pub(super) fn folder_set(&mut self, of: Option<Sort>, dir: Option<PathBuf>) -> Result<()> {
        if let Some(dir) = &dir {
            ensure!(dir.is_absolute(), "Type the whole path, from / on");
            ensure!(dir.is_dir(), "There is no folder {}", dir.display());
            // Found out now, and not by an export that took an hour.
            tempfile::Builder::new()
                .prefix(".trackcraft-")
                .tempfile_in(dir)
                .with_context(|| format!("No file can be written in {}", at_home(dir)))?;
        }
        let set = &mut self.shelf.settings;
        match of {
            Some(Sort::Bounces) => set.bounce.folder = dir,
            Some(sort) => {
                match dir {
                    Some(dir) => set.targets.own.insert(sort.id().into(), dir),
                    None => set.targets.own.remove(sort.id()),
                };
            }
            None => {
                // The choice that was made last counts for everything.
                set.targets.own.clear();
                set.bounce.folder = None;
                set.targets.all = dir;
            }
        }
        self.keep_settings();
        self.status = match of {
            Some(sort) => {
                let dir = at_home(&self.folder_for(sort)?);
                format!("New {} go to {}", sort.name(), middle(&dir, 60))
            }
            None => match &self.shelf.settings.targets.all {
                Some(dir) => format!("All new files go to {}", middle(&at_home(dir), 60)),
                None => "All new files go to their usual folders".into(),
            },
        };
        Ok(())
    }

    // ----------------------------------------------------------- choosing

    /// A press on the control of a folder. The other button goes back to the
    /// usual one.
    pub(super) fn folder_press(&mut self, of: Option<Sort>, d: i32) -> Result<()> {
        match d < 0 {
            true => self.folder_set(of, None),
            false => self.folder_choose(of),
        }
    }
    /// Choose a folder from a list, in which one goes from folder to folder.
    pub(super) fn folder_choose(&mut self, of: Option<Sort>) -> Result<()> {
        let own = of.and_then(|s| self.folder_own(s)).or(self.shelf.settings.targets.all.as_ref());
        let there = own.filter(|p| p.is_dir()).cloned();
        let dir = match there {
            Some(dir) => dir,
            None => self.folder_usual(of.unwrap_or(Sort::Songs))?,
        };
        self.shelf.filing.at = Some(dir);
        self.show_list(Scope::Folders(of))
    }
    /// Folders inside of the one that is shown.
    fn folders_in(&self) -> Vec<PathBuf> {
        const MOST: usize = 2000;
        let Some(dir) = &self.shelf.filing.at else {
            return vec![];
        };
        let all = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
        let plain = |p: &PathBuf| !saving::short(p).starts_with('.') && p.is_dir();
        let mut all: Vec<_> = all.filter(plain).take(MOST).collect();
        all.sort_by_key(|p| saving::short(p).to_lowercase());
        all
    }
    /// The rows ahead of the folders themselves, with what each is about.
    fn folder_rows(&self, of: Option<Sort>) -> Vec<(&'static str, String, Option<&'static str>)> {
        let at = self.shelf.filing.at.clone().unwrap_or_default();
        let up = at.parent().map(at_home);
        let usual = match of {
            Some(sort) => match &self.shelf.settings.targets.all {
                Some(dir) if sort != Sort::Bounces || dir.is_dir() => at_home(dir),
                _ => self.folder_usual(sort).map_or(String::new(), |p| at_home(&p)),
            },
            None => "The music folder, or the folders of the program".into(),
        };
        let chosen = match of {
            Some(sort) => self.folder_own(sort).is_some(),
            None => {
                self.shelf.settings.targets.all.is_some()
                    || Sort::ALL.iter().any(|s| self.folder_own(*s).is_some())
            }
        };
        let mut all = vec![
            ("Use this folder", at_home(&at), None),
            ("Go up", up.clone().unwrap_or_default(), up.is_none().then_some("This is the top")),
            ("Type a path", "A whole path. ~ stands for your home folder".into(), None),
            ("Back to usual", usual, (!chosen).then_some("It is the usual one already")),
        ];
        if of.is_none() {
            all.push(("File names", self.names_told().into(), None));
        }
        all
    }
    pub(super) fn folder_entries(&self, of: Option<Sort>) -> Vec<palette::Entry> {
        let scope = Scope::Folders(of);
        let row = |n: usize, name: String, category: &str, about: String, why| palette::Entry {
            name,
            category: category.into(),
            about,
            keys: String::new(),
            why,
            pick: palette::Pick::Listed(scope, n),
        };
        let first = self.folder_rows(of);
        let count = first.len();
        let first = first.into_iter().enumerate();
        let first = first.map(|(n, (name, about, why))| row(n, name.into(), "Choice", about, why));
        let all = self.folders_in().into_iter().enumerate();
        let all = all.map(|(k, p)| row(count + k, saving::short(&p), "Folder", at_home(&p), None));
        first.chain(all).collect()
    }
    pub(super) fn folder_run(&mut self, of: Option<Sort>, n: usize, name: &str) -> Result<()> {
        let at = self.shelf.filing.at.clone().context("Choose a folder again")?;
        let first = self.folder_rows(of).len();
        match n {
            0 => return self.folder_set(of, Some(at)),
            1 => self.shelf.filing.at = Some(at.parent().context("This is the top")?.into()),
            2 => {
                let title = match of {
                    Some(sort) => format!("Folder for {}", sort.name()),
                    None => "Folder for all new files".into(),
                };
                let text = at.display().to_string();
                let note = "A whole path. ~ stands for your home folder";
                self.enter(What::FolderFor(of), &title, text, note);
                return Ok(());
            }
            3 => return self.folder_set(of, None),
            4 if of.is_none() => return self.names_ask(),
            n => {
                let all = self.folders_in();
                let dir = all.get(n - first).filter(|p| saving::short(p) == name);
                self.shelf.filing.at = Some(dir.context("This folder is gone")?.clone());
            }
        }
        // On to the next choice, from there.
        self.show_list(Scope::Folders(of))
    }
    pub(super) fn folder_typed(&mut self, of: Option<Sort>, text: &str) -> Result<()> {
        if text.is_empty() {
            return self.folder_set(of, None);
        }
        let dir = names::expand(text)?;
        ensure!(dir.is_absolute(), "Type the whole path, from / on");
        self.folder_set(of, Some(dir))
    }

    // -------------------------------------------------------------- names

    /// The names of files that are no parts of the song: as the user has them, or
    /// the usual ones. `ending` says what they are.
    pub(super) fn named(
        &mut self,
        sort: Sort,
        facts: Facts,
        ending: &str,
    ) -> Result<PathBuf> {
        let scheme = self.scheme()?;
        let dir = self.folder_for(sort)?;
        let spec = Spec::default();
        let all = plan(&scheme, std::slice::from_ref(&facts), &spec, ending, &dir);
        let path = dir.join(&all[0].file);
        self.note_mended(all[0].mended, std::slice::from_ref(&path));
        Ok(path)
    }
    /// Say about these, once they are written, that their names were changed.
    pub(super) fn note_mended(&mut self, mended: bool, paths: &[PathBuf]) {
        let all = &mut self.shelf.filing.mended;
        all.retain(|p| !paths.contains(p));
        if mended {
            all.extend_from_slice(paths);
        }
    }
    /// What every name can say about the project.
    pub(super) fn project_facts(&self) -> Facts {
        let time = session::library::now();
        let here = trackcraft_native::util::ahead_of_utc(time as i64);
        Facts {
            project: self.title.clone(),
            date: session::library::day(time.saturating_add_signed(here)),
            ..Facts::default()
        }
    }
    /// The chosen names of files, or the usual ones.
    pub(super) fn scheme(&self) -> Result<Scheme> {
        match self.shelf.settings.export.files.trim() {
            "" => Scheme::read(USUAL),
            text => Scheme::read(text),
        }
    }
    /// Facts for a file with no audio in it.
    pub(super) fn plain_facts(&self, track: &str) -> Facts {
        Facts {
            track: track.into(),
            silent: true,
            ..self.project_facts()
        }
    }
    /// The same paths if nothing is there. Else it asks, and `again` starts
    /// over once there is an answer: then those that are taken get a number, and
    /// what was agreed to go is replaced by `files_landed`.
    pub(super) fn cleared(
        &mut self,
        paths: Vec<PathBuf>,
        again: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<Option<Vec<PathBuf>>> {
        let answer = self.shelf.filing.answer.take();
        let there = |p: &PathBuf| p.symlink_metadata().is_ok();
        let taken: Vec<&PathBuf> = paths.iter().filter(|p| there(p)).collect();
        let Some(first) = taken.first() else {
            return Ok(Some(paths));
        };
        let Some(replace) = answer else {
            let name = saving::short(first);
            let files = taken.iter().all(|p| p.is_file());
            let dir = first.parent().unwrap_or(Path::new("/"));
            let title = match taken.len() {
                1 => format!("{} is there already", middle(&name, 48)),
                n => format!("{n} of these files are there already"),
            };
            let next = saving::short(&free(first, &paths)?);
            self.ask(Ask {
                matter: Matter::Taken,
                title,
                lines: vec![
                    format!("In {}", middle(&at_home(dir), 60)),
                    format!("With a number it is {}", middle(&next, 48)),
                ],
                choices: match files {
                    true => vec!["Replace", "Add a number", "Cancel"],
                    // A folder may hold more than the program knows of.
                    false => vec!["Add a number", "Cancel"],
                },
                at: usize::from(files),
            });
            self.shelf.filing.again = Some(Box::new(again));
            return Ok(None);
        };
        let mut out: Vec<PathBuf> = vec![];
        let mut over = vec![];
        for p in &paths {
            if !there(p) {
                out.push(p.clone());
                continue;
            }
            let mut others = paths.clone();
            others.extend(out.iter().cloned());
            let from = free(p, &others)?;
            if replace && p.is_file() {
                over.push(Over {
                    from: from.clone(),
                    was: Stamp::of(p),
                    to: p.clone(),
                });
            }
            out.push(from);
        }
        let f = &mut self.shelf.filing;
        // What is left of an export that came to nothing.
        f.over.retain(|o| !out.contains(&o.from));
        f.over.extend(over);
        if paths.iter().any(|p| f.mended.contains(p)) {
            f.mended.extend(out.iter().cloned());
        }
        Ok(Some(out))
    }
    /// For a single file without parts of the song.
    pub(super) fn file_aimed(
        &mut self,
        sort: Sort,
        track: &str,
        ending: &str,
        again: impl FnOnce(&mut Studio) -> Result<()> + 'static,
    ) -> Result<Option<PathBuf>> {
        let facts = self.plain_facts(track);
        let path = self.named(sort, facts, ending)?;
        Ok(self.cleared(vec![path], again)?.and_then(|mut p| p.pop()))
    }
    pub(super) fn taken_answer(&mut self, choice: &str) -> Result<()> {
        let again = self.shelf.filing.again.take();
        self.shelf.filing.answer = match choice {
            "Replace" => Some(true),
            "Add a number" => Some(false),
            _ => {
                self.status = "Cancelled. No file was written".into();
                return Ok(());
            }
        };
        let done = again.map_or(Ok(()), |f| f(self));
        // What only goes on once audio is stretched asks again then.
        self.shelf.filing.answer = None;
        done
    }
    pub(super) fn filing_drop(&mut self) {
        self.shelf.filing.again = None;
    }
    /// Files are written. Those that take the place of others do so now. Gives
    /// where they are, and what is to be said about it.
    pub(super) fn files_landed(&mut self, files: Vec<PathBuf>) -> (Vec<PathBuf>, String) {
        let filing = &mut self.shelf.filing;
        let (over, rest) = std::mem::take(&mut filing.over)
            .into_iter()
            .partition::<Vec<_>, _>(|o| files.contains(&o.from));
        filing.over = rest;
        let mut said = String::new();
        let count = filing.mended.len();
        filing.mended.retain(|p| !files.contains(p));
        if filing.mended.len() < count {
            said += "   •   The name was changed, as disks do not take all of it";
        }
        let move_in = |f: PathBuf| {
            let Some(o) = over.iter().find(|o| o.from == f) else {
                return f;
            };
            // Somebody else may have written there while this one was made.
            let same = o.was.is_some() && Stamp::of(&o.to) == o.was;
            if same && fs::rename(&o.from, &o.to).is_ok() {
                return o.to.clone();
            }
            let (old, new) = (saving::short(&o.to), saving::short(&f));
            said += &format!("   •   {old} has changed meanwhile, so it stays, and this is {new}");
            f
        };
        (files.into_iter().map(move_in).collect(), said)
    }
    /// A file as the footer names it.
    pub(super) fn told_at(path: &Path) -> String {
        let dir = path.parent().map_or(String::new(), at_home);
        let dir = middle(dir.trim_end_matches('/'), 40);
        format!("{dir}/{}", middle(&saving::short(path), 64))
    }
}

#[cfg(test)]
#[path = "filing/tests.rs"]
mod tests;
