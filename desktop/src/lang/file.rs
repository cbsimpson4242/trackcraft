// SPDX-License-Identifier: GPL-3.0-or-later
//! Files with the words of a language. They are plain text:
//!
//! ```text
//! language: Deutsch                what the language calls itself
//! english: German
//! code: de
//! decimal: ,                       the sign in numbers, else a point
//! percent: apart                   a space before the sign, else none
//! direction: right-to-left         only where it is so
//! plural one: n = 1                forms of a word, in order. An empty rule
//! plural other:                    is for whatever is left
//!
//! # command.transport.play         the name of a text, which never changes
//! < Play or pause                  the English that it was written for
//! > Abspielen oder anhalten
//! ~ Abspielen                      shorter, for where the other has no room,
//!                                  with the same places if there are any. One
//!                                  stands for all forms
//!
//! # hearing.moved-to
//! < {name} was moved to {bus}      places may stand in any order
//! > {name} liegt jetzt auf {bus}
//!
//! # count.clip
//! <one {n} clip                    English always has these two
//! <other {n} clips
//! >one {n} Clip
//! >other {n} Clips
//!
//! # session.page
//! < Page
//! ?                                it waits for its words. English until then
//! ```
//!
//! `\n` in a text is a new line, and `\s` a space at its beginning or end. A
//! line that begins with `;` is a remark. The list of the program's own texts
//! has the same form with the English lines alone. A name with `@place` at its
//! end is a word that means something else there.
//!
//! Names that differ by their numbers alone, such as "Step 1" to "Step 64", have
//! one entry in common: `Step {n}`. A second number is `{m}`, a third one `{k}`.
//!
//! What is wrong with an entry is told in a report, and English stands in for
//! it. Nothing here trusts the file: its size, the length of every text, the
//! characters and the places are looked at.
use super::{
    own,
    rules::{self, Part, Rule},
};
use crate::told;
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
    sync::{Mutex, OnceLock},
};

/// The largest file that is read.
pub const MOST_BYTES: u64 = 8 << 20;
const MOST_ENTRIES: usize = 60_000;
/// Names with numbers that are kept once they were put into a language.
const MOST_NUMBERED: usize = 20_000;
/// Lines of a report. The rest is counted.
const MOST_LINES: usize = 500;
/// Between the two English forms of a text for one and for several.
const OR: char = '\u{1f}';

/// The texts of the program with their names, from `help/en/interface.lang`.
pub struct Texts {
    pub all: Vec<Entry>,
    by_name: HashMap<&'static str, usize>,
}
/// A text as the program has it.
#[derive(Debug)]
pub struct Entry {
    pub name: &'static str,
    /// The form for one of it, where there are two.
    pub one: Option<&'static str>,
    pub text: &'static str,
}
impl Entry {
    fn key(&self) -> &'static str {
        // Which place it is for, and both forms.
        let place = self.name.split_once('@').map(|(_, p)| p);
        match (place, self.one) {
            (Some(p), _) => leak(format!("{p}{OR}{OR}{}", self.text)),
            (None, Some(one)) => leak(format!("{one}{OR}{}", self.text)),
            (None, None) => self.text,
        }
    }
}
/// A text with its places as they stand in a file.
fn written(parts: &[Part]) -> String {
    let one = |p: &Part| match p {
        Part::Text(t) => t.clone(),
        Part::Place(name) => format!("{{{name}}}"),
    };
    parts.iter().map(one).collect()
}
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}
impl Texts {
    /// They are read once, when a language is.
    pub fn all() -> &'static Self {
        static ALL: OnceLock<Texts> = OnceLock::new();
        ALL.get_or_init(|| {
            let file = include_str!("../../../skia-studio/src/help/en/interface.lang");
            let read = Read::new(file);
            debug_assert!(read.bad.is_empty(), "{:?}", read.bad);
            let mut all = Self { all: vec![], by_name: HashMap::new() };
            for raw in read.entries {
                let (one, text) = match raw.english.as_slice() {
                    [(_, one), (_, many)] => (Some(leak(one.clone())), many),
                    [(_, text)] => (None, text),
                    _ => continue,
                };
                let name = leak(raw.name);
                all.by_name.insert(name, all.all.len());
                all.all.push(Entry { name, one, text: leak(text.clone()) });
            }
            all
        })
    }
    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(name).map(|i| &self.all[*i])
    }
}

/// What a language has for a text.
#[derive(Debug)]
enum Words {
    /// Without places.
    Plain(&'static str),
    Parts(Vec<Part>),
    /// In the order of the forms of the language.
    Forms(Vec<Vec<Part>>),
}
/// How complete a language is, and what is wrong with its file.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Texts of the program, and those that this language has words for.
    pub all: usize,
    pub have: usize,
    /// Those that say so with a question mark.
    pub waiting: usize,
    /// Written for another English text than the one there is now.
    pub changed: usize,
    pub missing: usize,
    /// Of texts that the program does not have.
    pub unused: usize,
    pub lines: Vec<Trouble>,
    /// How many lines did not fit.
    pub more: usize,
}
/// Something in a file that cannot be used.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub line: usize,
    /// The name of the text, where it is about one.
    pub about: String,
    pub why: &'static str,
}
impl Trouble {
    pub fn text(&self) -> String {
        match self.about.as_str() {
            "" => told!("Line {line}: {why}", line = self.line, why = self.why),
            about => told!("Line {line}, {about}: {why}", line = self.line, about = own(about), why = self.why),
        }
    }
}
impl Report {
    fn line(&mut self, line: usize, about: &str, why: &'static str) {
        if self.lines.len() < MOST_LINES {
            self.lines.push(Trouble { line, about: start(about), why });
        } else {
            self.more += 1;
        }
    }
    /// From 0 to 100, and 100 only if nothing is left.
    pub fn percent(&self) -> usize {
        self.have * 100 / self.all.max(1)
    }
}
/// A language with all of its words. It lives as long as the program.
#[derive(Debug)]
pub struct Tongue {
    /// As in `de`, for screen readers and speech.
    pub code: String,
    pub decimal: char,
    /// A space stands between a number and its percent sign.
    pub percent: bool,
    /// Names keep their capital letter within a sentence.
    pub capitals: bool,
    pub backwards: bool,
    forms: Vec<(String, Rule)>,
    words: HashMap<&'static str, Words>,
    /// Those for English words with two meanings, by where the word lies.
    twice: HashMap<*const u8, (usize, &'static str)>,
    /// Where its words lie, so that none is translated again.
    own: HashSet<*const u8>,
    /// The English of names in this language, for looking them up by either.
    back: HashMap<&'static str, String>,
    /// Names with numbers that were asked for, by their English.
    numbered: Mutex<HashMap<String, Option<&'static str>>>,
    /// A shorter wording for a name that may have no room, by the name.
    short: HashMap<&'static str, &'static str>,
    /// The same for texts with places, by their English.
    brief: HashMap<&'static str, Vec<Part>>,
    /// Texts that were put together and could be shorter, and how.
    told: Mutex<HashMap<String, String>>,
    pub report: Report,
}
// SAFETY: the addresses are only compared.
unsafe impl Send for Tongue {}
// SAFETY: as above.
unsafe impl Sync for Tongue {}

/// Words for a text that a file has none for, by the forms of the language.
/// Only the languages that `made.rs` makes up have any.
pub(super) type Make<'a> = &'a dyn Fn(&Entry, &[(String, Rule)]) -> Option<Vec<(String, String)>>;

impl Tongue {
    /// Read a file. Only one that does not even say what it is has no result.
    pub fn read(file: &str) -> Result<&'static Self, &'static str> {
        Self::made(file, &|_, _| None)
    }
    /// The same with words that the program makes up, see `made.rs`.
    pub(super) fn made(file: &str, make: Make) -> Result<&'static Self, &'static str> {
        if file.len() as u64 > MOST_BYTES {
            return Err("the file is too large");
        }
        let read = Read::new(file);
        let head = |name: &str| read.head.get(name).map(|t| t.trim()).filter(|t| !t.is_empty());
        head("language").ok_or("the file does not say which language it is")?;
        let code = head("code").unwrap_or("und");
        let proper = code.len() <= 16 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        let mut t = Self {
            code: if proper { code.into() } else { "und".into() },
            decimal: if head("decimal") == Some(",") { ',' } else { '.' },
            percent: head("percent") == Some("apart"),
            capitals: head("capitals") == Some("kept"),
            backwards: head("direction") == Some("right-to-left"),
            forms: read.forms.clone(),
            words: HashMap::new(),
            twice: HashMap::new(),
            own: HashSet::new(),
            back: HashMap::new(),
            numbered: Mutex::default(),
            short: HashMap::new(),
            brief: HashMap::new(),
            told: Mutex::default(),
            report: Report::default(),
        };
        let last = t.forms.last();
        if last.is_none_or(|(_, rule)| !rule.holds(0) || !rule.holds(1)) {
            t.forms = vec![
                ("one".into(), Rule::read("n = 1").unwrap()),
                ("other".into(), Rule::read("").unwrap()),
            ];
        }
        for (line, why) in &read.bad {
            t.report.line(*line, "", why);
        }
        let texts = Texts::all();
        t.report.all = texts.all.len();
        let mut seen = HashSet::new();
        for raw in &read.entries {
            let Some(entry) = texts.find(&raw.name) else {
                t.report.unused += 1;
                t.report.line(raw.line, &raw.name, "the program has no such text");
                continue;
            };
            seen.insert(entry.name);
            if raw.waits {
                t.report.waiting += 1;
                continue;
            }
            let now: Vec<&str> = entry.one.into_iter().chain([entry.text]).collect();
            let then: Vec<&str> = raw.english.iter().map(|e| e.1.as_str()).collect();
            if !then.is_empty() && then != now {
                t.report.changed += 1;
                t.report.line(raw.line, &raw.name, "the English is another one now");
            }
            let taken = t.take(entry, &raw.own).and_then(|_| t.shorten(entry, raw.short.as_deref()));
            if let Err(why) = taken {
                t.report.line(raw.line, &raw.name, why);
            }
        }
        for entry in &texts.all {
            if seen.contains(entry.name) {
                continue;
            }
            match make(entry, &t.forms) {
                Some(own) => t.take(entry, &own)?,
                None => t.report.missing += 1,
            }
        }
        for (place, word) in super::twice::ALL {
            let own = t.words.get(format!("{place}{OR}{OR}{word}").as_str());
            if let Some(Words::Plain(own)) = own {
                t.twice.insert(word.as_ptr(), (word.len(), own));
            }
        }
        Ok(Box::leak(Box::new(t)))
    }
    fn take(&mut self, entry: &Entry, own: &[(String, String)]) -> Result<(), &'static str> {
        let places = rules::parts(entry.text);
        // "One clip" has no place for the number, and a language may do the same.
        let single = entry.one.map(rules::parts);
        let check = |text: &str| -> Result<Vec<Part>, &'static str> {
            let parts = rules::parts(text);
            if text.trim().is_empty() {
                return Err("it is empty");
            }
            if text.contains('\n') && !entry.text.contains('\n') {
                return Err("it begins a new line where the English has only one");
            }
            // A made-up language is half as long again. More is no text.
            if text.chars().count() > entry.text.chars().count() * 4 + 60 {
                return Err("it is far too long");
            }
            let same = |all: &Vec<Part>| rules::same_places(&parts, all);
            if !same(&places) && !single.as_ref().is_some_and(same) {
                return Err("its places in braces are not those of the English");
            }
            Ok(parts)
        };
        let words = match (entry.one, own) {
            (None, [(form, text)]) if form.is_empty() => {
                let parts = check(text)?;
                match parts.as_slice() {
                    [Part::Text(plain)] => {
                        let plain = leak(plain.clone());
                        self.own.insert(plain.as_ptr());
                        // Only names are looked for, no sentences.
                        if plain != entry.text && entry.text.len() <= 80 {
                            let back = self.back.entry(plain).or_default();
                            if !back.is_empty() {
                                back.push(' ');
                            }
                            back.push_str(entry.text);
                        }
                        Words::Plain(plain)
                    }
                    _ => Words::Parts(parts),
                }
            }
            (Some(_), all) => {
                let mut forms = vec![];
                for (name, _) in &self.forms {
                    let text = all.iter().find(|(form, _)| form == name);
                    let text = text.ok_or("one of its forms is missing")?;
                    forms.push(check(&text.1)?);
                }
                if all.len() != self.forms.len() {
                    return Err("it has a form that the language does not have");
                }
                Words::Forms(forms)
            }
            _ => return Err("it needs one text and no forms"),
        };
        if self.words.insert(entry.key(), words).is_none() {
            self.report.have += 1;
        }
        Ok(())
    }
    fn shorten(&mut self, entry: &Entry, short: Option<&str>) -> Result<(), &'static str> {
        let Some(short) = short.map(str::trim) else { return Ok(()) };
        let word = match self.words.get(entry.key()) {
            Some(Words::Plain(word)) => word,
            Some(words) => {
                // One for all forms: the last of them is for any number.
                let all = match words {
                    Words::Forms(all) => all.as_slice(),
                    Words::Parts(parts) => std::slice::from_ref(parts),
                    _ => &[],
                };
                let places = |parts: &[Part]| {
                    let all = parts.iter().filter_map(|p| match p {
                        Part::Place(name) => Some(name.clone()),
                        Part::Text(_) => None,
                    });
                    all.collect::<BTreeSet<_>>()
                };
                let less = rules::parts(short);
                let long = |parts: &Vec<Part>| written(parts).chars().count();
                let most = all.iter().map(long).max().unwrap_or(0);
                if all.last().map(|a| places(a)) != Some(places(&less)) || short.chars().count() >= most {
                    return Err("its shorter wording is not shorter, or has other places");
                }
                self.brief.insert(entry.key(), less);
                return Ok(());
            }
            None => return Ok(()),
        };
        if short.is_empty() || short.contains(['\n', '{', '}']) || short.chars().count() >= word.chars().count() {
            return Err("its shorter wording is not shorter");
        }
        self.short.entry(word).or_insert_with(|| leak(short.into()));
        Ok(())
    }
    pub(super) fn shorter(&self, word: &str) -> Option<Cow<'static, str>> {
        let told = || self.told.lock().unwrap().get(word).cloned().map(Cow::Owned);
        self.short.get(word).copied().map(Cow::Borrowed).or_else(told)
    }
    /// Remember how a text that was put together would be shorter: in its own
    /// wording, or with shorter words in its places.
    pub(super) fn abridge<'a>(
        &self,
        key: &str,
        parts: &[Part],
        find: &dyn Fn(&str) -> Option<&'a str>,
        whole: &str,
    ) {
        let brief = self.brief.get(key);
        let places = parts.iter().filter_map(|p| match p {
            Part::Place(name) => Some((name, self.shorter(find(name)?)?)),
            Part::Text(_) => None,
        });
        let less: Vec<_> = places.collect();
        if brief.is_none() && less.is_empty() {
            return;
        }
        let less = |name: &str| less.iter().find(|l| l.0 == name).map(|l| &*l.1);
        let parts = brief.map_or(parts, Vec::as_slice);
        if self.told.lock().unwrap().contains_key(whole) {
            return;
        }
        self.could_be(whole, || rules::fill(parts, &|name| less(name).or_else(|| find(name))));
    }
    pub(super) fn could_be(&self, whole: &str, short: impl FnOnce() -> String) {
        let short = short();
        let mut told = self.told.lock().unwrap();
        let least = told.get(whole).map_or(whole, String::as_str);
        if short.chars().count() >= least.chars().count() {
            return;
        }
        // Times and positions come by all the time.
        if told.len() >= MOST_NUMBERED {
            told.clear();
        }
        told.insert(whole.into(), short);
    }
    pub(super) fn word(&self, text: &'static str) -> &'static str {
        if let Some(word) = self.twice.get(&text.as_ptr()).filter(|w| w.0 == text.len()) {
            return word.1;
        }
        match self.words.get(text) {
            Some(Words::Plain(word)) if !self.own.contains(&text.as_ptr()) => word,
            Some(Words::Parts(parts)) => self.fields(text, parts),
            None => self.numbers(text).unwrap_or_else(|| self.missed(text)),
            _ => text,
        }
    }
    /// A text that tells about fields such as {project}, which stay as they are.
    fn fields(&self, text: &str, parts: &[Part]) -> &'static str {
        let mut known = self.numbered.lock().unwrap();
        let new = || Some(leak(written(parts)));
        known.entry(text.into()).or_insert_with(new).unwrap_or_default()
    }
    /// A name with numbers in it, from the entry that all of its kind share.
    fn numbers(&self, text: &str) -> Option<&'static str> {
        if !text.bytes().any(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut known = self.numbered.lock().unwrap();
        if let Some(word) = known.get(text) {
            return *word;
        }
        // What comes back stays for good, so there is an end to it. English
        // stands in for the rest.
        if known.len() >= MOST_NUMBERED {
            return None;
        }
        let word = self.numbered(text).map(leak);
        known.insert(text.into(), word);
        word
    }
    /// The same for a text that may be any one, of which nothing is kept.
    fn numbered(&self, text: &str) -> Option<String> {
        let (form, numbers) = rules::numbered(text);
        let find = |name: &str| {
            let at = rules::NUMBERS.iter().position(|n| *n == name)?;
            numbers.get(at).map(String::as_str)
        };
        let word = match self.words.get(form.as_str()) {
            Some(Words::Parts(parts)) => {
                let word = rules::fill(parts, &find);
                self.abridge(&form, parts, &find, &word);
                Some(word)
            }
            _ => None,
        };
        // Even one without words has a decimal sign, as "1.5 kHz" does.
        let word = word.unwrap_or_else(|| text.into());
        let word = self.decimals(&word);
        (word != text).then_some(word)
    }
    /// How many names with numbers are kept.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.numbered.lock().unwrap().len()
    }
    /// Tests are told of texts that nobody can translate.
    fn missed(&self, text: &'static str) -> &'static str {
        #[cfg(test)]
        super::made::missed(text);
        text
    }
    /// The word for a text that may be one of the program or not.
    pub(super) fn known(&self, text: &str) -> Option<Cow<'static, str>> {
        match self.words.get(text) {
            Some(Words::Plain(word)) => Some(Cow::Borrowed(word)),
            Some(Words::Parts(parts)) => Some(Cow::Owned(written(parts))),
            None if text.bytes().any(|b| b.is_ascii_digit()) => self.numbered(text).map(Cow::Owned),
            _ => None,
        }
    }
    /// A word with a place of its own.
    pub(super) fn known_at(&self, place: &str, text: &str) -> Option<&'static str> {
        match self.words.get(format!("{place}{OR}{OR}{text}").as_str()) {
            Some(Words::Plain(word)) => Some(word),
            _ => None,
        }
    }
    /// The English of such a word.
    pub(super) fn back_at(&self, place: &str, text: &str) -> Option<&'static str> {
        let (begin, text) = (format!("{place}{OR}{OR}"), text.to_lowercase());
        self.words.iter().find_map(|(key, own)| match own {
            Words::Plain(own) if own.to_lowercase() == text => key.strip_prefix(begin.as_str()),
            _ => None,
        })
    }
    pub(super) fn back(&self, text: &str) -> Option<&str> {
        self.back.get(text).map(String::as_str)
    }
    pub(super) fn template(&self, key: &str) -> Option<&[Part]> {
        match self.words.get(key) {
            Some(Words::Parts(parts)) => Some(parts),
            _ => None,
        }
    }
    /// The form for so many.
    pub(super) fn several<'a>(
        &self,
        n: usize,
        one: &str,
        many: &str,
        find: &dyn Fn(&str) -> Option<&'a str>,
    ) -> Option<String> {
        let key = format!("{one}{OR}{many}");
        let Some(Words::Forms(all)) = self.words.get(key.as_str()) else { return None };
        let form = self.forms.iter().position(|(_, rule)| rule.holds(n as u64))?;
        let parts = all.get(form)?;
        let made = rules::fill(parts, find);
        self.abridge(&key, parts, find, &made);
        Some(made)
    }
    pub(super) fn count(&self, n: usize, one: &str) -> String {
        let (single, many) = (format!("{{n}} {one}"), format!("{{n}} {one}s"));
        let number = n.to_string();
        let find = |_: &str| Some(number.as_str());
        match self.several(n, &single, &many, &find) {
            Some(made) => made,
            None => format!("{n} {one}{}", if n == 1 { "" } else { "s" }),
        }
    }
    /// A space before every percent sign, where the language has one there.
    pub(super) fn apart(&self, text: String) -> String {
        if !self.percent || !text.contains('%') {
            return text;
        }
        let mut out = String::with_capacity(text.len() + 2);
        for c in text.chars() {
            if c == '%' && out.ends_with(|c: char| c.is_ascii_digit()) {
                out.push(' ');
            }
            out.push(c);
        }
        out
    }
    pub(super) fn decimals(&self, text: &str) -> String {
        match self.decimal {
            '.' => text.into(),
            sign => rules::decimals(text, sign).into_owned(),
        }
    }
}

/// An entry as it stands in a file.
struct Raw {
    line: usize,
    name: String,
    /// By form. A text without forms has a single one without a name.
    english: Vec<(String, String)>,
    own: Vec<(String, String)>,
    short: Option<String>,
    waits: bool,
}
/// A file taken apart, before it is compared with the program.
struct Read {
    head: HashMap<String, String>,
    forms: Vec<(String, Rule)>,
    entries: Vec<Raw>,
    bad: Vec<(usize, &'static str)>,
}
impl Read {
    fn new(file: &str) -> Self {
        let mut r = Self { head: HashMap::new(), forms: vec![], entries: vec![], bad: vec![] };
        let mut names = HashSet::new();
        for (n, line) in file.trim_start_matches('\u{feff}').lines().enumerate() {
            let (n, line) = (n + 1, line.trim());
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix("# ") {
                let name = name.trim();
                if r.entries.len() == MOST_ENTRIES {
                    r.bad.push((n, "there are too many texts"));
                    break;
                }
                if !names.insert(name.to_string()) {
                    r.bad.push((n, "this text is there twice"));
                }
                r.entries.push(Raw {
                    line: n,
                    name: name.into(),
                    english: vec![],
                    own: vec![],
                    short: None,
                    waits: false,
                });
                continue;
            }
            let Some(raw) = r.entries.last_mut() else {
                match line.split_once(':') {
                    Some((key, text)) => match key.trim().strip_prefix("plural ") {
                        Some(form) => match Rule::read(text) {
                            Some(rule) if r.forms.len() < 8 => r.forms.push((form.trim().into(), rule)),
                            _ => r.bad.push((n, "this is no rule for a plural")),
                        },
                        None => {
                            r.head.insert(key.trim().into(), text.trim().into());
                        }
                    },
                    None => r.bad.push((n, "no text has begun yet")),
                }
                continue;
            };
            if line == "?" {
                raw.waits = true;
                continue;
            }
            if let Some(short) = line.strip_prefix("~ ") {
                match clean(short) {
                    Ok(short) if raw.short.is_none() => raw.short = Some(short),
                    Ok(_) => r.bad.push((n, "there are two shorter wordings")),
                    Err(why) => r.bad.push((n, why)),
                }
                continue;
            }
            let side = match line.chars().next() {
                Some('<') => &mut raw.english,
                Some('>') => &mut raw.own,
                _ => {
                    r.bad.push((n, "it begins with no mark"));
                    continue;
                }
            };
            let (form, text) = line[1..].split_once(' ').unwrap_or((&line[1..], ""));
            match clean(text) {
                Ok(text) if side.len() < 8 => side.push((form.into(), text)),
                Ok(_) => r.bad.push((n, "there are too many forms")),
                Err(why) => r.bad.push((n, why)),
            }
        }
        r
    }
}
/// Which language a file is in, without reading all of it.
pub fn code(file: &str) -> Option<&str> {
    let head = file.lines().take_while(|l| !l.starts_with("# "));
    head.filter_map(|l| l.split_once(':')).find(|(key, _)| key.trim() == "code").map(|(_, c)| c.trim())
}
fn start(text: &str) -> String {
    text.chars().take(40).collect()
}
/// A text of a file without its marks, or what is wrong with it.
fn clean(text: &str) -> Result<String, &'static str> {
    if text.len() > 4_000 {
        return Err("the text is too long");
    }
    let text = text.replace("\\n", "\n").replace("\\s", " ");
    // Marks that turn the direction would reach into what stands beside it.
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{61c}');
    if text.chars().any(|c| c.is_control() && c != '\n' || turns(c)) {
        return Err("it has characters that are no text");
    }
    Ok(text)
}
