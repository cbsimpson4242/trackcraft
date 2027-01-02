// SPDX-License-Identifier: GPL-3.0-or-later
//! The manual over the whole window: contents by area or what a search finds,
//! with the text beside it. Its other page is the key reference, made from the
//! registry with the keys as they are now.
use super::{search::Found, *};
use crate::{
    studio::commands::{registry, Context, Run},
    workspace::help::{book_rows, key_rows},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// A part of the contents, which opens and closes.
    Area(String),
    Found(Found),
    /// A heading in the key reference, which cannot be chosen.
    Group(String),
    Command(usize),
}
pub struct Manual {
    /// The key reference is on show.
    pub keys: bool,
    pub query: String,
    pub rows: Vec<Entry>,
    pub at: usize,
    pub top: usize,
    /// The part of the contents that is open.
    pub open: Option<String>,
    /// Only keys that work on the page below.
    pub here: bool,
    /// Whose keys work there, strongest first.
    pub layers: Vec<Context>,
    pub reader: Reader,
    index: Rc<search::Index>,
}
/// Rows of the key reference for a search. Every action that has a key or can
/// be given one is there once, below its page and its category.
pub fn commands(map: &keymap::Keymap, query: &str, here: Option<&[Context]>) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    let mut group = String::new();
    for (i, c) in registry().list.iter().enumerate() {
        // Lowering a control is in the reference with the control.
        let lower = matches!(c.run, Run::Control(_, _, _, -1));
        if lower && map.keys(i).is_empty() {
            continue;
        }
        if let Some(layers) = here {
            let works = |k: &Chord| map.find(layers, *k) == Some(i);
            if !map.keys(i).iter().any(works) {
                continue;
            }
        }
        let keys: Vec<_> = map.keys(i).iter().map(Chord::label).collect();
        let place = told!("{category} {context}", category = c.category, context = c.context.name());
        let fits = palette::score(query, &c.name.text(), &place, &keys.join(", "), &c.about.text());
        if !query.trim().is_empty() && fits.is_none() {
            continue;
        }
        let title = match c.context.name() {
            name if name == c.category => name.to_string(),
            name => told!("{category}   •   {name}", category = c.category, name),
        };
        if title != group {
            group = title.clone();
            out.push(Entry::Group(title));
        }
        out.push(Entry::Command(i));
    }
    out
}
impl Manual {
    pub fn chosen(&self) -> Option<&Entry> {
        self.rows.get(self.at)
    }
    fn takes(&self, i: usize) -> bool {
        self.rows
            .get(i)
            .is_some_and(|r| !matches!(r, Entry::Group(_)))
    }
    fn shown(&self, height: f32) -> usize {
        match self.keys {
            true => key_rows(height),
            false => book_rows(height),
        }
    }
    /// Move the chosen row, past headings.
    fn step(&mut self, d: i32, shown: usize) {
        let last = self.rows.len().saturating_sub(1) as i32;
        let mut to = (self.at as i32 + d).clamp(0, last);
        let way = if d < 0 { -1 } else { 1 };
        while (0..=last).contains(&to) && !self.takes(to as usize) {
            to += way;
        }
        if (0..=last).contains(&to) {
            self.at = to as usize;
        }
        self.follow(shown);
    }
    fn follow(&mut self, shown: usize) {
        let count = self.rows.len();
        // The heading of the first row comes into view with it.
        let head = self.at.saturating_sub(1);
        let from = if self.takes(head) { self.at } else { head };
        self.top = self
            .top
            .clamp((self.at + 1).saturating_sub(shown), from)
            .min(count.saturating_sub(shown));
    }
    pub fn wheel(&mut self, up: f32) {
        let to = self.top as i32 - (up * 3.).round() as i32;
        self.top = to.clamp(0, self.rows.len().saturating_sub(1) as i32) as usize;
    }
}

impl Studio {
    /// Open the manual or the key reference, go from one to the other, or
    /// close the one on show.
    pub(in crate::studio) fn help_manual(&mut self, keys: bool) -> Result<()> {
        self.release()?;
        if self
            .desk
            .help
            .manual
            .as_ref()
            .is_some_and(|m| m.keys == keys)
        {
            self.desk.help.manual = None;
            return Ok(());
        }
        self.hover = None;
        self.desk.palette = None;
        self.desk.editor = None;
        let layers = self.layers_below();
        let place = match &self.desk.help.panel {
            Some(p) => p.reader.place.clone(),
            None => Place::topic("guide.window"),
        };
        match &mut self.desk.help.manual {
            Some(m) => m.keys = keys,
            None => {
                let index = Rc::new(search::Index::new(&self.desk.help.texts));
                self.desk.help.manual = Some(Manual {
                    keys,
                    query: String::new(),
                    rows: vec![],
                    at: 0,
                    top: 0,
                    open: None,
                    here: false,
                    layers,
                    reader: Reader::at(place),
                    index,
                })
            }
        }
        if let Some(m) = &mut self.desk.help.manual {
            m.query.clear();
        }
        self.book_find();
        self.book_locate();
        self.help_refresh();
        Ok(())
    }
    /// The help speaks another language now.
    pub(in crate::studio) fn manual_turned(&mut self) {
        if let Some(m) = &mut self.desk.help.manual {
            m.index = Rc::new(search::Index::new(&self.desk.help.texts));
            self.book_find();
            self.book_locate();
        }
        self.help_refresh();
    }
    /// Show the row of the topic that is open.
    fn book_locate(&mut self) {
        let shown_in = self.over_height();
        let g = &mut self.desk.help;
        let Some(m) = g.manual.as_mut().filter(|m| !m.keys) else {
            return;
        };
        let area = Some(g.texts.area(&m.reader.place.topic).to_string()).filter(|a| !a.is_empty());
        if m.query.trim().is_empty() && area.is_some() && m.open != area {
            m.open = area;
            self.book_find();
        }
        let Some(m) = &mut self.desk.help.manual else {
            return;
        };
        let topic = &m.reader.place.topic;
        let here = |r: &Entry| matches!(r, Entry::Found(f) if f.place.topic == *topic);
        if let Some(at) = m.rows.iter().position(here) {
            m.at = at;
            m.follow(m.shown(shown_in));
        }
    }
    /// Make the list for what is typed.
    fn book_find(&mut self) {
        let height = self.over_height();
        let (g, map) = (&mut self.desk.help, &self.desk.map);
        let Some(m) = &mut g.manual else { return };
        let blank = m.query.trim().is_empty();
        m.rows = match m.keys {
            true => commands(map, &m.query, m.here.then_some(m.layers.as_slice())),
            false if !blank => m
                .index
                .find(&m.query)
                .into_iter()
                .map(Entry::Found)
                .collect(),
            false => {
                let mut rows = vec![];
                let mut area = "";
                for t in search::topics(&g.texts) {
                    if g.texts.area(&t.id) != area {
                        area = g.texts.area(&t.id);
                        rows.push(Entry::Area(area.into()));
                    }
                    if m.open.as_deref() == Some(area) {
                        let family = article::thing(&t.id).and_then(|t| t.family());
                        rows.push(Entry::Found(Found {
                            place: Place::topic(&t.id),
                            title: g.texts.title(&t.id),
                            side: say(family.unwrap_or_default()).into(),
                        }));
                    }
                }
                rows
            }
        };
        (m.at, m.top) = (0, 0);
        let shown = m.shown(height);
        if !m.takes(0) {
            m.step(1, shown);
        }
        if !blank {
            self.book_open();
        }
    }
    /// The chosen row shows its text.
    fn book_open(&mut self) {
        if let Some(m) = self.desk.help.manual.as_mut().filter(|m| !m.keys) {
            if let Some(Entry::Found(f)) = m.chosen() {
                let place = f.place.clone();
                // Going through a list leaves no trail behind.
                if m.reader.place != place {
                    m.reader.show(place);
                }
            }
        }
        self.help_refresh();
    }
    pub(in crate::studio) fn help_type(&mut self, text: &str) {
        let Some(m) = &mut self.desk.help.manual else {
            return;
        };
        let room = 60usize.saturating_sub(m.query.chars().count());
        let new = text.chars().filter(|c| !c.is_control()).take(room);
        let before = m.query.len();
        m.query.extend(new);
        if m.query.len() != before {
            self.book_find();
        }
    }
    pub(in crate::studio) fn book_key(&mut self, k: Key) -> Result<()> {
        let height = self.over_height();
        let Some(m) = &mut self.desk.help.manual else {
            return Ok(());
        };
        let shown = m.shown(height);
        // The key reference is a list alone.
        if !m.keys && m.reader.key(k) {
            self.help_refresh();
            if matches!(k, Key::Follow | Key::Back | Key::Forward) {
                self.book_locate();
            }
            return Ok(());
        }
        match k {
            Key::Close => {
                self.desk.help.manual = None;
                return Ok(());
            }
            Key::Keys(keys) => return self.help_manual(keys),
            Key::Here => {
                m.here = !m.here;
                m.keys = true;
                self.book_find();
                return Ok(());
            }
            Key::Erase | Key::Wipe => {
                match k {
                    Key::Wipe => m.query.clear(),
                    _ => drop(m.query.pop()),
                }
                let blank = m.query.is_empty();
                self.book_find();
                if blank {
                    self.book_locate();
                }
                return Ok(());
            }
            Key::Move(d) => m.step(d, shown),
            Key::Leaf(d) => m.step(d * shown as i32, shown),
            Key::First => m.step(i32::MIN / 2, shown),
            Key::Last => m.step(i32::MAX / 2, shown),
            Key::Fold(open) => return self.book_fold(open),
            Key::Follow => return self.book_enter(),
            _ => return Ok(()),
        }
        self.book_open();
        Ok(())
    }
    /// Open or close a part of the contents.
    fn book_fold(&mut self, open: bool) -> Result<()> {
        let height = self.over_height();
        let Some(m) = self.desk.help.manual.as_mut().filter(|m| !m.keys) else {
            return Ok(());
        };
        let area = match m.chosen() {
            Some(Entry::Area(a)) => Some(a.clone()),
            _ if m.query.trim().is_empty() => m.open.clone(),
            _ => None,
        };
        let Some(area) = area else { return Ok(()) };
        m.open = open.then(|| area.clone());
        self.book_find();
        if let Some(m) = &mut self.desk.help.manual {
            let head = |r: &Entry| *r == Entry::Area(area.clone());
            m.at = m.rows.iter().position(head).unwrap_or(0);
            // As much of it in view as there is room for.
            m.top = m.at;
            m.follow(m.shown(height));
        }
        Ok(())
    }
    /// Enter on a row: into the contents, into the text, or from an action to
    /// what is told about it.
    fn book_enter(&mut self) -> Result<()> {
        let Some(m) = &mut self.desk.help.manual else {
            return Ok(());
        };
        match m.chosen().cloned() {
            Some(Entry::Area(a)) => {
                let open = m.open.as_ref() != Some(&a);
                return self.book_fold(open);
            }
            Some(Entry::Command(i)) => {
                (m.keys, m.query) = (false, String::new());
                m.reader.go(focus::of_command(i));
                self.book_find();
                self.book_locate();
            }
            // On to the links of the text.
            Some(Entry::Found(_)) => {
                m.reader.key(Key::Link(1));
            }
            _ => {}
        }
        self.help_refresh();
        Ok(())
    }
    /// A click on a row in view.
    pub(in crate::studio) fn book_press(&mut self, i: usize) -> Result<()> {
        let Some(m) = &mut self.desk.help.manual else {
            return Ok(());
        };
        let i = m.top + i;
        if !m.takes(i) {
            return Ok(());
        }
        m.at = i;
        match m.chosen() {
            Some(Entry::Found(_)) => self.book_open(),
            _ => return self.book_enter(),
        }
        Ok(())
    }
}
