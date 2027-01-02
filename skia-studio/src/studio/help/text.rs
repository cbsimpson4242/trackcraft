// SPDX-License-Identifier: GPL-3.0-or-later
//! The texts of the help, as plain files with one topic after the other.
//!
//! A file begins with `area: name` and `order: number`, for the contents, and
//! may have remarks as `note: words`. Then:
//!
//! ```text
//! # device.Gain               a topic, named after its entry in a table
//! title: Gain                 where the table has no name for it
//! see: device.Tool            other topics
//! share: filter, amp          blocks of settings kept under `# shared.filter`
//! A paragraph on one line.
//! - An item of a list.
//! * spread.0: What the small picture of that name shows.
//! ## A heading
//! = Mix: What a setting does. Its range comes from the table.
//! = Drive                     the same as in the shared block
//! = [Group] Type: Where several groups have a setting of one name.
//! > Low: An output.
//! < Gate: An input.
//! ! view.fit view.left: Commands that belong here, by id.
//! ! mixer.*                   all that begin so
//! ```
//!
//! `#` in a name stands for any number, and commas join several names. In a
//! text, `[topic|words]` is a link and `<command.id>` the key of a command.
use crate::lang::own;
use std::collections::{BTreeMap, HashMap};

/// What a line that begins with a mark is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Setting,
    Input,
    Output,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    pub group: Option<String>,
    pub names: Vec<String>,
    /// Empty for the text of a shared block.
    pub text: String,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Text(String),
    Item(String),
    /// The name of a picture, and what is said beside it.
    Picture(String, String),
    Heading(String),
    /// By its place in `Topic::rows`.
    Row(usize),
    Commands {
        ids: Vec<String>,
        text: String,
    },
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Topic {
    pub id: String,
    pub area: String,
    pub order: i32,
    /// Where it stands in its file, for the contents.
    pub line: usize,
    pub title: Option<String>,
    pub see: Vec<String>,
    pub share: Vec<String>,
    pub rows: Vec<Row>,
    pub lines: Vec<Line>,
}

/// Whether a name with `#` for any number is this one.
pub fn fits(pattern: &str, name: &str) -> bool {
    let mut rest = name;
    let mut parts = pattern.split('#');
    let first = parts.next().unwrap_or_default();
    let Some(after) = rest.strip_prefix(first) else {
        return false;
    };
    rest = after;
    for part in parts {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        // A name may have a sharp of its own, but then it is written out.
        if digits == 0 {
            return false;
        }
        let Some(after) = rest[digits..].strip_prefix(part) else {
            return false;
        };
        rest = after;
    }
    rest.is_empty()
}
impl Row {
    /// How exactly this row speaks of a setting: a name that is written out
    /// goes before one with a number left open.
    fn rank(&self, kind: Kind, group: Option<&str>, name: &str) -> Option<u8> {
        if self.kind != kind {
            return None;
        }
        let near = match (&self.group, group) {
            (None, _) => 0,
            (Some(a), Some(b)) if a == b || fits(a, b) => 2,
            _ => return None,
        };
        if self.names.iter().any(|n| n == name) {
            return Some(near + 1);
        }
        self.names.iter().any(|n| fits(n, name)).then_some(near)
    }
}
impl Topic {
    /// The row that speaks of a setting or port.
    pub fn row(&self, kind: Kind, group: Option<&str>, name: &str) -> Option<usize> {
        let ranks = self.rows.iter().enumerate();
        let ranks = ranks.filter_map(|(i, r)| Some((r.rank(kind, group, name)?, i)));
        // The first of those that fit as well.
        ranks
            .max_by_key(|(rank, i)| (*rank, usize::MAX - i))
            .map(|r| r.1)
    }
    /// All words of its own, for a search and for counting.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        let lines = self.lines.iter().filter_map(|l| match l {
            Line::Text(t) | Line::Item(t) | Line::Heading(t) | Line::Picture(_, t) => {
                Some(t.as_str())
            }
            Line::Commands { text, .. } => Some(text.as_str()),
            Line::Row(_) => None,
        });
        lines.chain(self.rows.iter().map(|r| r.text.as_str()))
    }
}

fn list(text: &str) -> Vec<String> {
    let parts = text.split(',').map(str::trim);
    parts.filter(|p| !p.is_empty()).map(String::from).collect()
}
fn row(kind: Kind, line: &str) -> Row {
    let line = line.trim();
    let (group, line) = match line.strip_prefix('[').and_then(|l| l.split_once("] ")) {
        Some((group, rest)) => (Some(group.to_string()), rest),
        None => (None, line),
    };
    let (names, text) = line.split_once(": ").unwrap_or((line, ""));
    Row {
        kind,
        group,
        names: list(names),
        text: text.trim().into(),
    }
}
/// Read one file. What cannot be understood is told by line, and left out.
pub fn parse(file: &str) -> (Vec<Topic>, Vec<String>) {
    let (mut topics, mut bad) = (Vec::<Topic>::new(), vec![]);
    let (mut area, mut order) = (String::new(), 0);
    // Properties come right after the name of a topic.
    let mut head = false;
    for (n, line) in file.lines().enumerate() {
        let (n, line) = (n + 1, line.trim());
        if line.is_empty() {
            continue;
        }
        if let Some(id) = line.strip_prefix("# ") {
            let id = id.trim().to_string();
            if topics.iter().any(|t| t.id == id) {
                bad.push(told!("line {n}: {id} is there twice", n, id));
            }
            topics.push(Topic {
                id,
                area: area.clone(),
                order,
                line: n,
                ..Topic::default()
            });
            head = true;
            continue;
        }
        let Some(t) = topics.last_mut() else {
            match line.split_once(": ") {
                Some(("area", name)) => area = name.trim().into(),
                Some(("order", at)) => order = at.trim().parse().unwrap_or(0),
                // For whoever reads the file.
                Some(("note", _)) => {}
                _ => bad.push(told!("line {n}: no topic yet", n)),
            }
            continue;
        };
        if head {
            match line.split_once(": ") {
                Some(("title", x)) => {
                    t.title = Some(x.trim().into());
                    continue;
                }
                Some(("see", x)) => {
                    t.see = list(x);
                    continue;
                }
                Some(("share", x)) => {
                    t.share = list(x);
                    continue;
                }
                _ => head = false,
            }
        }
        let mark = |m: &str| line.strip_prefix(m);
        if let Some(x) = mark("## ") {
            t.lines.push(Line::Heading(x.trim().into()));
        } else if let Some(x) = mark("- ") {
            t.lines.push(Line::Item(x.trim().into()));
        } else if let Some(x) = mark("* ") {
            let (name, text) = x.split_once(": ").unwrap_or((x, ""));
            let line = Line::Picture(name.trim().into(), text.trim().into());
            t.lines.push(line);
        } else if let Some(x) = mark("! ") {
            let (ids, text) = x.split_once(": ").unwrap_or((x, ""));
            t.lines.push(Line::Commands {
                ids: ids.split_whitespace().map(String::from).collect(),
                text: text.trim().into(),
            });
        } else if let Some((kind, x)) = [
            ("= ", Kind::Setting),
            ("> ", Kind::Output),
            ("< ", Kind::Input),
        ]
        .iter()
        .find_map(|(m, k)| Some((*k, mark(m)?)))
        {
            t.lines.push(Line::Row(t.rows.len()));
            t.rows.push(row(kind, x));
        } else {
            t.lines.push(Line::Text(line.into()));
        }
    }
    (topics, bad)
}

/// All topics in one language.
#[derive(Default)]
pub struct Book {
    topics: BTreeMap<String, Topic>,
    /// Blocks of settings and the words of the help itself.
    shared: HashMap<String, Topic>,
    /// What could not be read, by file.
    pub bad: Vec<String>,
}
impl Book {
    pub fn read<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut book = Self::default();
        for (name, text) in files {
            let (topics, bad) = parse(text);
            book.bad.extend(bad.iter().map(|b| told!("{name}, {b}", name = own(name), b = own(b))));
            for t in topics {
                let twice = match t.id.strip_prefix("shared.") {
                    Some(id) => book.shared.insert(id.to_string(), t).map(|t| t.id),
                    None => book.topics.insert(t.id.clone(), t).map(|t| t.id),
                };
                if let Some(id) = twice {
                    book.bad.push(told!("{name}, {id} is there twice", name = own(name), id));
                }
            }
        }
        book
    }
    pub fn topic(&self, id: &str) -> Option<&Topic> {
        self.topics.get(id)
    }
    pub fn topics(&self) -> impl Iterator<Item = &Topic> {
        self.topics.values()
    }
    #[cfg(test)]
    pub fn shared(&self) -> impl Iterator<Item = (&String, &Topic)> {
        self.shared.iter()
    }
    /// Blocks that a topic takes rows from: those it names, then the one that
    /// all of its kind have.
    pub fn blocks<'a>(&'a self, t: &'a Topic) -> impl Iterator<Item = &'a Topic> {
        let kind = t.id.split('.').next().unwrap_or_default();
        let names = t.share.iter().map(String::as_str).chain([kind]);
        names.filter_map(|n| self.shared.get(n))
    }
    /// The text for a setting or port of a topic, and the block and row that
    /// it is in.
    pub fn about<'a>(
        &'a self,
        t: &'a Topic,
        kind: Kind,
        group: Option<&str>,
        name: &str,
    ) -> Option<(&'a Topic, usize)> {
        let own = t.row(kind, group, name);
        if let Some(i) = own.filter(|i| !t.rows[*i].text.is_empty()) {
            return Some((t, i));
        }
        let mut blocks = self.blocks(t);
        blocks.find_map(|b| Some((b, b.row(kind, group, name)?)))
    }
    /// A word or sentence of the help's own, with `{0}` filled in.
    pub fn word(&self, name: &str) -> Option<&str> {
        let t = self.topics.get("words")?;
        let i = t.row(Kind::Setting, None, name)?;
        Some(&t.rows[i].text)
            .filter(|t| !t.is_empty())
            .map(|t| t.as_str())
    }
}

/// A piece of a line of text.
#[derive(Clone, Debug, PartialEq)]
pub enum Span {
    Text(String),
    /// Another topic, and what is written for it.
    Link(String, String),
    /// The key of a command, by id.
    Key(String),
}
/// Split a text at its links and keys.
pub fn spans(text: &str) -> Vec<Span> {
    let (mut out, mut plain, mut rest) = (vec![], String::new(), text);
    let mut push = |plain: &mut String, span: Option<Span>| {
        if !plain.is_empty() {
            out.push(Span::Text(std::mem::take(plain)));
        }
        out.extend(span);
    };
    while let Some(c) = rest.chars().next() {
        let link = || {
            let (inside, after) = rest.strip_prefix('[')?.split_once(']')?;
            let (id, words) = inside.split_once('|')?;
            Some((Span::Link(id.into(), words.into()), after))
        };
        let key = || {
            let (id, after) = rest.strip_prefix('<')?.split_once('>')?;
            let named = id.contains('.') && !id.contains(' ');
            named.then(|| (Span::Key(id.into()), after))
        };
        match link().or_else(key) {
            Some((span, after)) => {
                push(&mut plain, Some(span));
                rest = after;
            }
            None => {
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    push(&mut plain, None);
    out
}
