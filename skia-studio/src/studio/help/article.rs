// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts a topic together: its text, the settings of the thing it is about with
//! their ranges, the controls of its page, the commands that belong to it with
//! the keys they have now, and links. The panel, the manual and the written
//! files all show what is made here.
use super::{
    pages, pictures,
    text::{self, spans, Book, Line, Span, Topic},
    things::{Fact, Range, Thing},
    Place,
};
use crate::studio::{
    commands::{registry, Context, Run},
    controls::{self, Control},
    keymap::{self, Keymap},
};
use crate::lang::{known, say, Show};
use std::{collections::HashMap, sync::OnceLock};

/// What the files of the help are about. In another language they have the same
/// line `area:`, and the name of it comes from the words of the interface.
#[cfg_attr(not(test), allow(dead_code))] // The tool that lists all texts reads it.
pub const AREAS: [&str; 17] = crate::texts![
    "Controllers", "Devices in devices", "Drum sounds", "Editing", "Getting started",
    "In step with others", "Instruments", "Modulators", "Note effects", "Pages and panels",
    "Patch modules", "Sound and mixing", "Sound devices", "Sounds and presets", "Touch and pen",
    "Tour", "Windows and displays",
];
/// The texts in the language that was chosen, over those in English. A topic
/// that is missing in one is taken from the other.
#[derive(Default)]
pub struct Texts {
    pub own: Option<Book>,
}
const FILES: &[(&str, &str)] = &[
    ("words", include_str!("../../help/en/words.txt")),
    ("start", include_str!("../../help/en/start.txt")),
    ("pages", include_str!("../../help/en/pages.txt")),
    ("windows", include_str!("../../help/en/windows.txt")),
    ("browser", include_str!("../../help/en/browser.txt")),
    ("editors", include_str!("../../help/en/editors.txt")),
    ("tools", include_str!("../../help/en/tools.txt")),
    ("fingers", include_str!("../../help/en/fingers.txt")),
    ("sound", include_str!("../../help/en/sound.txt")),
    ("control", include_str!("../../help/en/control.txt")),
    ("sync", include_str!("../../help/en/sync.txt")),
    ("instruments", include_str!("../../help/en/instruments.txt")),
    ("drums", include_str!("../../help/en/drums.txt")),
    ("notefx", include_str!("../../help/en/notefx.txt")),
    ("containers", include_str!("../../help/en/containers.txt")),
    ("devices", include_str!("../../help/en/devices.txt")),
    ("modulators", include_str!("../../help/en/modulators.txt")),
    ("modules-1", include_str!("../../help/en/modules-1.txt")),
    ("modules-2", include_str!("../../help/en/modules-2.txt")),
    ("modules-3", include_str!("../../help/en/modules-3.txt")),
    ("modules-4", include_str!("../../help/en/modules-4.txt")),
    ("tour", include_str!("../../help/en/tour.txt")),
];
pub fn english() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| {
        // The words of controller scripts and network addresses come from the
        // tables that they are looked up in.
        let made = crate::studio::control::reference::text();
        Book::read(FILES.iter().copied().chain([("reference", made.as_str())]))
    })
}
impl Texts {
    fn books(&self) -> impl Iterator<Item = &Book> {
        self.own.iter().chain([english()])
    }
    pub fn topic(&self, id: &str) -> Option<&Topic> {
        self.books().find_map(|b| b.topic(id))
    }
    /// The part of the contents that a topic is in. It goes by the English
    /// files, so that a topic of another language stays among the others.
    pub fn area(&self, id: &str) -> &str {
        let found = english().topic(id).or_else(|| self.topic(id));
        found.map_or("", |t| t.area.as_str())
    }
    /// What is said about a setting or port of a topic.
    pub fn about(&self, id: &str, fact: &Fact) -> Option<&str> {
        self.books().find_map(|b| {
            let t = b.topic(id)?;
            let (t, i) = b.about(t, fact.mark, fact.group.as_deref(), &fact.name)?;
            Some(t.rows[i].text.as_str()).filter(|t| !t.is_empty())
        })
    }
    /// The name of a topic, for headings and links.
    pub fn title(&self, id: &str) -> String {
        let own = self.topic(id).and_then(|t| t.title.clone());
        own.or_else(|| Some(say(thing(id)?.name()).to_string()))
            .unwrap_or_else(|| id.to_string())
    }
    /// One of the help's own words.
    pub fn word(&self, name: &str) -> String {
        let found = self.books().find_map(|b| b.word(name));
        found.unwrap_or(name).to_string()
    }
    /// The same with `{0}` and `{1}` filled in.
    pub fn say(&self, name: &str, with: &[&str]) -> String {
        let mut text = self.word(name);
        for (i, x) in with.iter().enumerate() {
            text = text.replace(&format!("{{{i}}}"), x);
        }
        text
    }
    /// A range in words, such as "20 Hz to 20 kHz. Normally 1 kHz".
    pub fn range(&self, r: &Range) -> String {
        // A list of keys or numbers says no more than its ends.
        let mut text = match r.names.as_slice() {
            [] => self.say("range", &[&r.low, &r.high]),
            all if all.len() > 24 => {
                let (first, last) = (&all[0], &all[all.len() - 1]);
                self.say("many", &[&all.len().to_string(), first, last])
            }
            all => self.say("choice", &[&all.join(", ")]),
        };
        text += ". ";
        text += &self.say("normal", &[&r.normal]);
        if r.fixed {
            text += ". ";
            text += &self.word("fixed");
        }
        text
    }
}

/// The table entry that a topic is about.
pub fn thing(id: &str) -> Option<Thing> {
    static ALL: OnceLock<HashMap<String, Thing>> = OnceLock::new();
    let all = ALL.get_or_init(|| Thing::all().into_iter().map(|t| (t.id(), t)).collect());
    all.get(id).copied()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(Vec<Span>),
    Item(Vec<Span>),
    /// A small picture with its title, and what is said about it.
    Picture {
        title: &'static str,
        values: Vec<f32>,
        about: Vec<Span>,
    },
    Heading(String),
    Setting {
        name: String,
        range: String,
        about: Vec<Span>,
    },
    /// An action with its keys. By its place in the registry.
    Command {
        at: usize,
        about: String,
    },
    /// A control of a page, and the action that its keys belong to.
    Control {
        control: Control,
        at: Option<usize>,
    },
    /// Another topic.
    Link(String),
}
pub struct Article {
    pub title: String,
    /// What sort of thing it is about, such as "Sound device • Tone".
    pub kind: String,
    /// Every piece, and the name of the row that it is.
    pub pieces: Vec<(Option<String>, Piece)>,
}

/// The row of a setting in its topic.
pub fn setting_row(group: Option<&str>, name: &str) -> String {
    format!("{}/{name}", group.unwrap_or_default())
}
/// The action behind a control, which has its keys.
pub fn action_of(c: &Control) -> Option<usize> {
    match c.alias() {
        Some(id) => registry().find(id),
        None => registry().find(&c.id()),
    }
}
/// The controls that a page tells about, sorted once for all of them.
fn controls_of(id: &str) -> &'static [Control] {
    static ALL: OnceLock<HashMap<&'static str, Vec<Control>>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let mut all: HashMap<&'static str, Vec<Control>> = HashMap::new();
        for c in controls::all() {
            if let Some(page) = pages::of_control(&c) {
                all.entry(page).or_default().push(c);
            }
        }
        all
    });
    all.get(id).map_or(&[], Vec::as_slice)
}
/// Commands that a line of a topic names: single ones, or all that begin alike.
pub fn named(ids: &[String]) -> Vec<usize> {
    let mut out = vec![];
    for id in ids {
        match id.strip_suffix('*') {
            Some(start) => {
                let all = registry().list.iter().enumerate();
                let own = |c: &crate::studio::commands::Command| {
                    c.id.starts_with(start) && !matches!(c.run, Run::Control(..))
                };
                out.extend(all.filter(|(_, c)| own(c)).map(|(i, _)| i));
            }
            None => out.extend(registry().find(id)),
        }
    }
    out
}
/// The topic that an action belongs to. Controls belong to their page.
pub fn home(at: usize) -> Option<&'static str> {
    static ALL: OnceLock<HashMap<usize, &'static str>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let mut all = HashMap::new();
        let book = english();
        // One that is named by itself goes before a group that it is in.
        for whole in [false, true] {
            for t in book.topics() {
                for line in &t.lines {
                    let Line::Commands { ids, .. } = line else {
                        continue;
                    };
                    let mine = ids.iter().filter(|i| i.ends_with('*') == whole);
                    for at in named(&mine.cloned().collect::<Vec<_>>()) {
                        all.entry(at).or_insert(t.id.as_str());
                    }
                }
            }
        }
        all
    });
    if let Some(id) = all.get(&at) {
        return Some(id);
    }
    match registry().list.get(at)?.run {
        Run::Control(sheet, group, label, _) => {
            let own = controls::find(sheet, group, label);
            let page = own.and_then(|c| pages::of_control(&c));
            page.or(Some(pages::of_sheet(sheet)))
        }
        _ => None,
    }
}

impl Texts {
    pub fn article(&self, place: &Place) -> Article {
        let id = place.topic.as_str();
        if let Some(name) = id.strip_prefix("command.") {
            if let Some(at) = registry().find(name) {
                return self.card(at);
            }
        }
        let mut pieces = vec![];
        let topic = self.topic(id);
        let mut facts = thing(id).map(Thing::facts).unwrap_or_default();
        let lines = topic.map(|t| t.lines.as_slice()).unwrap_or_default();
        // An action that has a line of its own is not told again with a group.
        let single: Vec<usize> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Commands { ids, .. } => Some(ids),
                _ => None,
            })
            .flat_map(|ids| {
                let own: Vec<_> = ids.iter().filter(|i| !i.ends_with('*')).cloned().collect();
                named(&own)
            })
            .collect();
        for line in lines {
            match line {
                Line::Text(t) => pieces.push((None, Piece::Text(spans(t)))),
                Line::Item(t) => pieces.push((None, Piece::Item(spans(t)))),
                Line::Picture(name, t) => {
                    let about = spans(t);
                    pieces.push((
                        None,
                        match pictures::find(name) {
                            Some((title, values)) => Piece::Picture {
                                title,
                                values,
                                about,
                            },
                            None => Piece::Item(about),
                        },
                    ))
                }
                Line::Heading(t) => pieces.push((None, Piece::Heading(t.clone()))),
                Line::Commands { ids, text } => {
                    for one in ids {
                        for at in named(std::slice::from_ref(one)) {
                            if one.ends_with('*') && single.contains(&at) {
                                continue;
                            }
                            let c = &registry().list[at];
                            let about = match text.is_empty() {
                                true => c.about.to_string(),
                                false => text.clone(),
                            };
                            pieces.push((Some(c.id.to_string()), Piece::Command { at, about }));
                        }
                    }
                }
                // Settings come in the order of the table.
                Line::Row(_) => {}
            }
        }
        for (mark, title) in [
            (text::Kind::Setting, "settings"),
            (text::Kind::Input, "inputs"),
            (text::Kind::Output, "outputs"),
        ] {
            let (mine, rest): (Vec<_>, Vec<_>) = facts.into_iter().partition(|f| f.mark == mark);
            facts = rest;
            let mut group = None;
            for (n, f) in mine.iter().enumerate() {
                if n == 0 && f.group.is_none() {
                    pieces.push((None, Piece::Heading(self.word(title))));
                }
                if f.group.is_some() && f.group != group {
                    group = f.group.clone();
                    pieces.push((None, Piece::Heading(known(group.as_deref().unwrap_or_default()).show().into_owned())));
                }
                let range = f.range.as_ref().map_or(String::new(), |r| self.range(r));
                let about = spans(self.about(id, f).unwrap_or_default());
                let row = setting_row(f.group.as_deref(), &f.name);
                let name = known(&f.name).show().into_owned();
                pieces.push((Some(row), Piece::Setting { name, range, about }));
            }
        }
        let mut group = "";
        for control in controls_of(id).iter().copied() {
            if group.is_empty() {
                pieces.push((None, Piece::Heading(self.word("controls"))));
            }
            if group != control.group {
                group = control.group;
                pieces.push((None, Piece::Heading(say(group).into())));
            }
            let at = action_of(&control);
            pieces.push((Some(control.id()), Piece::Control { control, at }));
        }
        let see = topic.map(|t| t.see.as_slice()).unwrap_or_default();
        if !see.is_empty() {
            pieces.push((None, Piece::Heading(self.word("see"))));
            pieces.extend(see.iter().map(|id| (None, Piece::Link(id.clone()))));
        }
        Article {
            title: self.title(id),
            kind: self.kind(id),
            pieces,
        }
    }
    /// What sort of thing a topic is about.
    pub fn kind(&self, id: &str) -> String {
        let area = known(self.area(id)).show().into_owned();
        match thing(id).and_then(Thing::family) {
            Some(family) => told!("{area}   •   {family}", area, family),
            None => area,
        }
    }
    /// A single action, without a text of its own.
    fn card(&self, at: usize) -> Article {
        let c = &registry().list[at];
        let about = c.about.to_string();
        let mut pieces = vec![(Some(c.id.to_string()), Piece::Command { at, about })];
        let works = match c.context {
            Context::Global => self.word("everywhere"),
            other => self.say("only", &[other.name()]),
        };
        pieces.push((None, Piece::Text(vec![Span::Text(works)])));
        if let Some(home) = home(at) {
            pieces.push((None, Piece::Heading(self.word("see"))));
            pieces.push((None, Piece::Link(home.into())));
        }
        Article {
            title: c.name.to_string(),
            kind: told!("{word}   •   {category}", word = self.word("command"), category = c.category),
            pieces,
        }
    }
}

impl Piece {
    /// Where its links lead, in the order of the text.
    pub fn links(&self) -> Vec<String> {
        match self {
            Self::Text(all)
            | Self::Item(all)
            | Self::Picture { about: all, .. }
            | Self::Setting { about: all, .. } => {
                let link = |s: &Span| match s {
                    Span::Link(id, _) => Some(id.clone()),
                    _ => None,
                };
                all.iter().filter_map(link).collect()
            }
            Self::Link(id) => vec![id.clone()],
            _ => vec![],
        }
    }
}
/// The keys of an action as they are now, or nothing.
pub fn keys(map: &Keymap, at: usize) -> String {
    keymap::brief(map.keys(at))
}
/// A text without marks, with the keys that its commands have.
pub fn plain(texts: &Texts, map: &Keymap, all: &[Span]) -> String {
    let word = |s: &Span| match s {
        Span::Text(t) => t.clone(),
        Span::Link(_, words) => words.clone(),
        Span::Key(id) => key_name(texts, map, id),
    };
    all.iter().map(word).collect()
}
/// The first key of a command, or how else to find it.
pub fn key_name(texts: &Texts, map: &Keymap, id: &str) -> String {
    let Some(at) = registry().find(id) else {
        return id.into();
    };
    match map.keys(at).first() {
        Some(key) => key.label(),
        None => texts.say("no-key", &[&registry().list[at].name.text()]),
    }
}
