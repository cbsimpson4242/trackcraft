// SPDX-License-Identifier: GPL-3.0-or-later
//! Which language the program speaks: the setting for it, the list of all
//! languages with how much of the program each has words for, and what is wrong
//! with the file of the one in use. The words themselves are looked up by
//! `lang.rs`, and what a file looks like is told in `lang/file.rs`.
//!
//! A language is one that comes with the program, or a folder inside the
//! folder “languages” beside the settings. The file `interface.lang` there has
//! the words of the interface and the files that end in `.txt` those of the
//! help. A folder that is named like a language of the program goes before it.
use super::{
    commands::{Context, Rows, Run},
    help::{export, text::Book},
    lists::Scope,
    palette::{Entry, Pick},
    *,
};
use crate::lang::{file, Context as _, Tongue};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Mutex,
};

/// The setting for the language of the desktop. No folder is listed under it.
pub const SYSTEM: &str = "=system";
const ENGLISH: &str = "English";
/// The words of the interface in the folder of a language.
const FILE: &str = "interface.lang";

/// A language that comes with the program.
pub struct Built {
    pub name: &'static str,
    pub code: &'static str,
    pub file: &'static str,
    /// Texts of the help, by file.
    pub help: &'static [(&'static str, &'static str)],
}
macro_rules! built {
    ($name:literal $code:literal: $($help:literal)*) => { Built {
        name: $name,
        code: $code,
        file: include_str!(concat!("../help/", $code, "/interface.lang")),
        help: &[$(($help, include_str!(concat!("../help/", $code, "/", $help, ".txt")))),*],
    } };
}
pub const BUILT: &[Built] = &[
    built!("Deutsch" "de": "words" "start" "pages" "browser" "editors" "sound" "tour"),
    built!("Español" "es": "words" "start" "pages" "browser" "editors" "sound" "tour"),
];

/// How much of the program a language has words for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    /// From 0 to 100, or nothing without a file for the interface.
    pub interface: Option<usize>,
    /// Topics of the help, and how many there are in English.
    pub topics: usize,
    pub all: usize,
}
impl Cover {
    fn of(tongue: Option<&Tongue>, book: Option<&Book>) -> Self {
        let english = help::article::english();
        let has = |b: &Book| english.topics().filter(|t| b.topic(&t.id).is_some()).count();
        Self {
            interface: tongue.map(|t| t.report.percent()),
            topics: book.map_or(0, has),
            all: english.topics().count(),
        }
    }
    /// For the list: every number there is.
    fn text(&self) -> String {
        let help = told!("help {topics} of {all} topics", topics = self.topics, all = self.all);
        match self.interface {
            Some(n) => told!("Interface {n}%   •   {help}", n, help),
            None => told!("Interface in English   •   {help}", help),
        }
    }
}

/// A file that was read once is not read again, as its words stay for as long
/// as the program runs.
pub(super) fn known(text: &str) -> Result<&'static Tongue, &'static str> {
    type Known = Mutex<Option<HashMap<(usize, u64), &'static Tongue>>>;
    static ALL: Known = Mutex::new(None);
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    let key = (text.len(), hash.finish());
    let mut all = ALL.lock().unwrap();
    let all = all.get_or_insert_default();
    if let Some(t) = all.get(&key) {
        return Ok(*t);
    }
    let t = Tongue::read(text)?;
    all.insert(key, t);
    Ok(t)
}
/// The codes of the languages that the desktop asks for, the first one first.
/// None of them is English, or what stands behind English counts no more.
fn wanted(look: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |name: &str| look(name).filter(|v| !v.is_empty());
    let place = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG"));
    let Some(place) = place else { return vec![] };
    let code = |t: &str| {
        let t = t.split(['.', '@']).next().unwrap_or_default();
        t.replace('_', "-").to_lowercase()
    };
    if ["c", "posix"].contains(&&*code(&place)) {
        return vec![];
    }
    // A list of its own for the words of programs goes first.
    let list = set("LANGUAGE").unwrap_or_default();
    let all = list.split(':').chain([&*place]).map(code).filter(|c| !c.is_empty());
    all.take_while(|c| *c != "en" && !c.starts_with("en-")).collect()
}
/// Whether a language is the one that is asked for: `de` is for `de-at`, too.
fn suits(code: &str, wanted: &str) -> bool {
    let (code, base) = (code.to_lowercase(), wanted.split('-').next());
    code == wanted || Some(&*code) == base
}
/// Tests begin in English wherever they run.
fn desktop() -> Vec<String> {
    match cfg!(test) {
        true => vec![],
        false => wanted(|name| std::env::var(name).ok()),
    }
}

#[rustfmt::skip]
pub(super) fn register(r: &mut Rows) {
    use Run::Call;
    r.section("Help", Context::Global, 0);
    r.add("help.languages", &[], "Languages", "Choose the language of the program from a list that tells how complete each one is", Call(Studio::languages_show));
    r.add("help.language-gaps", &[], "Gaps of the language", "List what is missing or wrong in the file of the language in use", Call(Studio::language_gaps_show)).when(|a| a.language_gaps_refusal());
}

impl Studio {
    /// The folder of a language that somebody put there.
    fn language_folder(&self, name: &str) -> Option<PathBuf> {
        let g = &self.desk.help;
        g.languages.iter().any(|l| l == name).then(|| g.folder.as_ref().map(|f| f.join(name)))?
    }
    /// The words and the help of a language, by its name.
    fn language_of(&self, name: &str) -> Result<(Option<&'static Tongue>, Option<Book>)> {
        let built = BUILT.iter().find(|b| b.name == name);
        let folder = self.language_folder(name);
        ensure!(built.is_some() || folder.is_some(), "it is not in the folder languages");
        let own = folder.as_ref().map(|f| f.join(FILE)).filter(|f| f.exists());
        let words = match (&own, built) {
            (Some(path), _) => {
                ensure!(path.metadata()?.len() <= file::MOST_BYTES, "a file is too large");
                Some(std::fs::read_to_string(path)?)
            }
            (None, Some(b)) => Some(b.file.to_string()),
            _ => None,
        };
        let tongue = words.map(|t| known(&t).map_err(|e| anyhow!(e))).transpose()?;
        let book = match folder.map(|f| export::read(&f)) {
            Some(Ok(book)) => Some(book),
            // Words of the interface alone are enough.
            Some(Err(e)) if tongue.is_none() => return Err(e),
            _ => built.filter(|b| !b.help.is_empty()).map(|b| Book::read(b.help.iter().copied())),
        };
        Ok((tongue, book))
    }
    /// The language that is meant by the setting. English has no name.
    fn language_chosen(&self) -> String {
        let name = &self.prefs.set.language;
        if name != SYSTEM {
            return name.clone();
        }
        for want in desktop() {
            let own = self.desk.help.languages.iter().find(|l| {
                let path = self.language_folder(l).map(|f| f.join(FILE));
                let text = path.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
                file::code(&text).is_some_and(|c| suits(c, &want))
            });
            let built = BUILT.iter().find(|b| suits(b.code, &want)).map(|b| b.name.to_string());
            if let Some(name) = own.cloned().or(built) {
                return name;
            }
        }
        String::new()
    }
    /// Look for languages, and speak the one that is chosen.
    pub(super) fn language_settle(&mut self) {
        let g = &mut self.desk.help;
        g.languages = g.folder.as_deref().map(export::languages).unwrap_or_default();
        g.texts.own = None;
        g.turn += 1;
        let name = self.language_chosen();
        let read = match name.is_empty() {
            true => Ok((None, None)),
            false => self.language_of(&name),
        };
        let (tongue, book) = match read {
            Ok(all) => all,
            Err(e) => {
                lang::speak(None);
                self.status = said!("{name} not read, {e:#}", name, e);
                (None, None)
            }
        };
        let before = lang::now().map(std::ptr::from_ref);
        lang::speak(tongue);
        if let Some(first) = book.as_ref().and_then(|b| b.bad.first()) {
            let bad = book.as_ref().map_or(0, |b| b.bad.len());
            self.status = said!("{bad} lines of the help not read: {first}", bad, first);
        }
        self.desk.help.texts.own = book;
        self.desk.help.cover = Cover::of(tongue, self.desk.help.texts.own.as_ref());
        if before != lang::now().map(std::ptr::from_ref) {
            self.language_turned();
        }
    }
    /// What was put together in the old language is made again.
    fn language_turned(&mut self) {
        self.desk.help.hint.rest();
        self.viewer.again();
        self.arrange_refresh();
        self.inspect_refresh();
        self.refresh_tools(self.desk.height);
        self.manual_turned();
        self.browser.words();
        self.browser_again();
        if let Some(scope) = self.desk.palette.as_ref().map(|p| p.scope) {
            self.palette_open(scope);
        }
        self.access_settle(true);
    }
    /// Every language by the name that the setting keeps.
    fn languages_all(&self) -> Vec<String> {
        let mut all = vec![SYSTEM.to_string(), String::new()];
        all.extend(BUILT.iter().map(|b| b.name.into()));
        for l in &self.desk.help.languages {
            if !all.contains(l) {
                all.push(l.clone());
            }
        }
        all
    }
    fn language_use(&mut self, name: String) {
        self.prefer(|s| s.language = name);
        self.status.clear();
        self.language_settle();
        if self.status.is_empty() {
            self.status = said!("Language: {language_name}", language_name = self.language_name());
        }
    }
    pub(super) fn language_step(&mut self, d: i32) -> Result<()> {
        self.language_settle();
        let mut all = self.languages_all();
        let at = all.iter().position(|l| *l == self.prefs.set.language);
        let next = (at.unwrap_or(1) as i32 + d).rem_euclid(all.len() as i32) as usize;
        self.language_use(all.swap_remove(next));
        Ok(())
    }
    /// What the setting is called on its page.
    pub(super) fn language_name(&self) -> String {
        self.language_called(&self.prefs.set.language)
    }
    fn language_called(&self, name: &str) -> String {
        match name {
            SYSTEM => say("As the system says").into(),
            "" => ENGLISH.into(),
            name => name.into(),
        }
    }
    /// The same for the page of settings, with how complete it is. English has
    /// every word.
    pub(super) fn language_told(&self) -> String {
        let name = self.language_name();
        match (self.desk.help.cover.interface, self.language_meant()) {
            (None, _) => name,
            (Some(n), None) => told!("{name}, {n}%", name, n),
            (Some(n), Some(meant)) => told!("System: {name}, {n}%", name = meant, n),
        }
    }
    pub(super) fn languages_show(&mut self) -> Result<()> {
        self.language_settle();
        self.show_list(Scope::Languages)
    }
    pub(super) fn language_gaps_refusal(&self) -> Option<&'static str> {
        let none = lang::now().is_none();
        none.then_some("The interface is in English, which has no gaps")
    }
    fn language_gaps_show(&mut self) -> Result<()> {
        if let Some(why) = self.language_gaps_refusal() {
            bail!(why);
        }
        self.show_list(Scope::LanguageGaps)
    }
    pub(super) fn languages_entries(&self, scope: Scope) -> Vec<Entry> {
        let row = |n: usize, name: String, category: String, about: String| Entry {
            name,
            category,
            about,
            keys: String::new(),
            why: None,
            pick: Pick::Listed(scope, n),
        };
        if scope == Scope::LanguageGaps {
            return self.language_gaps().into_iter().enumerate()
                .map(|(n, (name, about))| row(n, name, say("Language").into(), about))
                .collect();
        }
        let line = |(n, name): (usize, String)| {
            let about = match &*name {
                "" => say("What the program is written in").to_string(),
                SYSTEM => match self.language_meant() {
                    Some(name) => told!("The language of the desktop, now {name}", name),
                    None => say("The language of the desktop, else English").into(),
                },
                name => match self.language_of(name) {
                    Ok((t, book)) => Cover::of(t, book.as_ref()).text(),
                    Err(e) => told!("{name} not read, {e:#}", name = lang::own(name), e),
                },
            };
            let used = name == self.prefs.set.language;
            let used = if used { say("In use") } else { say("Language") };
            row(n, self.language_called(&name), used.into(), about)
        };
        self.languages_all().into_iter().enumerate().map(line).collect()
    }
    /// What the desktop asks for, while that is the setting.
    fn language_meant(&self) -> Option<String> {
        let name = self.language_chosen();
        (self.prefs.set.language == SYSTEM && !name.is_empty()).then_some(name)
    }
    pub(super) fn languages_start(&self) -> usize {
        let all = self.languages_all();
        all.iter().position(|l| *l == self.prefs.set.language).unwrap_or(1)
    }
    pub(super) fn languages_run(&mut self, scope: Scope, n: usize) -> Result<()> {
        if scope == Scope::Languages {
            let name = self.languages_all().into_iter().nth(n);
            self.language_use(name.context("This is no longer available")?);
        }
        Ok(())
    }
    /// What the file of the language in use lacks, and what is wrong with it.
    fn language_gaps(&self) -> Vec<(String, String)> {
        let Some(t) = lang::now() else { return vec![] };
        let r = &t.report;
        let mut all = vec![(
            told!("{have} of {all} texts", have = r.have, all = r.all),
            told!(
                "{waiting} wait for words   •   {missing} are missing   •   {changed} have another English now   •   {unused} are not used",
                waiting = r.waiting,
                missing = r.missing,
                changed = r.changed,
                unused = r.unused
            ),
        )];
        all.extend(r.lines.iter().map(|l| (l.text(), String::new())));
        if r.more > 0 {
            all.push((told!("{more} more lines", more = r.more), String::new()));
        }
        let c = &self.desk.help.cover;
        all.push((c.text(), say("Topics that are missing appear in English").into()));
        all
    }
}

#[cfg(test)]
#[path = "languages/tests.rs"]
mod tests;
