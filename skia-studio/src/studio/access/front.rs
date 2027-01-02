// SPDX-License-Identifier: GPL-3.0-or-later
//! The start page, the page of templates, what is in a project that is not
//! open, and the small forms over the pages: what is said about them, and what
//! a reader does there.
use super::{
    model::{Focus, Row, Sheet, Way},
    names::{room, Card, Room},
    tree::{Role, State},
    *,
};
use crate::{
    bridge::Spot,
    session::{
        catalog::{usual::Kind, Found},
        library::day,
    },
    studio::{
        browser::inside::{self, Inside},
        commands::Step,
        dialog::{Button, Dialog, Field, Press},
        start::{self, length},
        templates,
    },
};
use anyhow::bail;

const GONE: &str = "This is no longer there";

/// The keys of the rows.
fn start_mark(at: start::At) -> String {
    match at {
        start::At::New(n) => format!("begin {n}"),
        start::At::Copy(n) => format!("copy {n}"),
        start::At::Row(n) => format!("project {n}"),
    }
}
fn stock_mark(at: templates::At) -> String {
    match at {
        templates::At::Card(n) => format!("template {n}"),
        templates::At::Usual(n) => format!("usual {n}"),
        templates::At::Gone(n) => format!("deleted {n}"),
    }
}
/// A place in several lists as one number.
fn flat(list: usize, n: usize) -> usize {
    n * 3 + list
}
/// The title of the group that a row of a project's contents is in.
fn group(i: &Inside, at: usize) -> &'static str {
    let above = i.rows.iter().take(at).rev();
    let mut heads = above.filter_map(|r| match r {
        inside::Row::Head(name, _) => Some(*name),
        inside::Row::Entry(_) => None,
    });
    heads.next().unwrap_or("")
}

impl Studio {
    // -------------------------------------------------------- the start page

    fn start_project(&self, n: usize) -> Option<&Found> {
        self.front.rows.get(n).map(|f| &**f)
    }
    pub(super) fn start_card(&self, part: start::Part, name: Option<String>) -> Option<Card> {
        use start::Part as P;
        let rooms = vec![self.page_room()];
        let of = |n: u16| self.start_project(self.front.top + n as usize);
        let button = |what: &str, n: u16| {
            let name = format!("{what} {}", of(n)?.name());
            Some(Card::new(Role::Button, name, rooms.clone()))
        };
        match part {
            P::Do(_) => Some(Card::new(Role::Button, name?, rooms)),
            P::Pin(n) => Some(button("Keep on top:", n)?.on(self.start_pinned(of(n)?))),
            P::Find(n) => button("Say where it is now:", n),
            P::Folder(n) => button("Show the folder of", n),
            P::Inside(n) => button("Look inside", n),
            P::Remove(n) => button("Take from this list:", n),
            // Told from the lists that they are in.
            P::Panel | P::Field | P::New(_) | P::Copy(_) | P::Row(_) => None,
        }
    }
    pub(super) fn start_made(&self, part: start::Part) -> Option<String> {
        use start::{At, Part as P};
        Some(match part {
            P::Field => "start search".into(),
            P::New(n) => start_mark(At::New(n as usize)),
            P::Copy(n) => start_mark(At::Copy(n as usize)),
            P::Row(n) => start_mark(At::Row(self.front.top + n as usize)),
            _ => return None,
        })
    }
    pub(super) fn tell_start(&self, s: &mut Sheet) -> Option<Focus> {
        use start::At;
        let f = &self.front;
        let page = s.rooms(&[self.page_room()]);
        let hint = "Search projects, folders and comments";
        let k = s.entry(page, "start search", hint, &f.text);
        s.lead(k, Way::Search);
        let at = |list: fn(usize) -> At, n: usize| (f.at == Some(list(n))).then_some(n);
        let here = |list, count: usize| (0..count).find_map(|n| at(list, n));
        let count = f.cards.len() + 1;
        let list = room("begin", Role::List, "New project");
        s.list(page, &list, count, here(At::New, count), |n| {
            let own = n.checked_sub(1).and_then(|i| f.cards.get(i));
            let name = own.map_or("Empty project", String::as_str);
            let mut r = Row::new(start_mark(At::New(n)), name.to_string(), Way::Start(At::New(n)));
            let known = own.and_then(|name| self.stock.named(name));
            r.about = match own {
                None => "A new project without tracks".into(),
                Some(_) => known.map_or(String::new(), |t| t.about.text.clone()),
            };
            r
        });
        if !f.copies.is_empty() {
            let count = f.copies.len();
            let list = room("copies", Role::List, "Recovery copies");
            s.list(page, &list, count, here(At::Copy, count), |n| {
                let c = &f.copies[n];
                let name = format!("{}, kept {}", c.title, projects::ago(c.time));
                let mut r = Row::new(start_mark(At::Copy(n)), name, Way::Start(At::Copy(n)));
                r.about = "Work that was not saved. Opening it leaves your files alone".into();
                r
            });
        }
        let count = f.rows.len();
        let list = room("projects list", Role::List, "Projects");
        s.list(page, &list, count, here(At::Row, count), |n| {
            let p = &f.rows[n];
            let word = |on: bool, word: &'static str| if on { word } else { "" };
            let mut parts = vec![
                p.name(),
                word(self.start_is_open(p), "open").into(),
                word(self.start_pinned(p), "kept on top").into(),
            ];
            match (&p.seen, p.gone) {
                (_, true) => parts.push("moved, renamed or deleted".into()),
                (None, _) => parts.push(p.trouble.clone()),
                (Some(g), _) => {
                    parts.push(format!("changed {}", day(p.stamp.0 / 1_000_000_000)));
                    parts.push(format!("length {}", length(g.frames)));
                    parts.push(say::value(&format!("{:.2} BPM", g.bpm().f64())));
                    parts.push(say::count(g.tracks, "track"));
                }
            }
            let name = say::list(parts.iter().map(String::as_str));
            let mut r = Row::new(start_mark(At::Row(n)), name, Way::Start(At::Row(n)));
            let folder = p.path.parent().map(|d| format!("In {}", d.display()));
            let said = p.seen.as_ref().map_or("", |g| &g.comment);
            r.about = say::list([said, &folder.unwrap_or_default()]);
            r
        });
        let at = f.at.unwrap_or(At::New(0));
        let place = match at {
            At::New(n) => flat(0, n),
            At::Copy(n) => flat(1, n),
            At::Row(n) => flat(2, n),
        };
        Some(Focus::Key(match self.on_rows("start", &f.text, place, f.own) {
            true => start_mark(at),
            false => "start search".into(),
        }))
    }

    // ------------------------------------------------- the page of templates

    pub(super) fn stock_card(&self, part: templates::Part, name: Option<String>) -> Option<Card> {
        use templates::Part as P;
        let rooms = vec![self.page_room()];
        let name = match part {
            P::Do(_) => name?,
            P::Plain(k) => format!("Make plain again: {}", Kind::ALL.get(k as usize)?.name()),
            P::Restore(n) => {
                let t = self.stock.gone.get(self.stock.under + n as usize)?;
                format!("Bring back {}", t.name)
            }
            P::Panel | P::Field | P::Card(_) | P::Usual(_) | P::Gone(_) => return None,
        };
        Some(Card::new(Role::Button, name, rooms))
    }
    pub(super) fn stock_made(&self, part: templates::Part) -> Option<String> {
        match part {
            templates::Part::Field => Some("template search".into()),
            // Their buttons are told by themselves.
            templates::Part::Plain(_) | templates::Part::Restore(_) => None,
            part => self.stock_at(part).map(stock_mark),
        }
    }
    pub(super) fn tell_stock(&self, s: &mut Sheet) -> Option<Focus> {
        use templates::At;
        let t = &self.stock;
        let page = s.rooms(&[self.page_room()]);
        let hint = "Search names, descriptions and tags";
        let k = s.entry(page, "template search", hint, &t.text);
        s.lead(k, Way::Search);
        let (mut card, mut usual, mut gone) = (None, None, None);
        match t.at {
            At::Card(n) => card = Some(n),
            At::Usual(n) => usual = Some(n),
            At::Gone(n) => gone = Some(n),
        }
        let base = self.template_base();
        let list = room("templates", Role::List, "Templates");
        s.list(page, &list, t.cards.len() + 1, card, |n| {
            let own = n.checked_sub(1).and_then(|i| t.cards.get(i));
            let begins = match base == own.map(|t| t.name.as_str()) {
                true => "new projects start here",
                false => "",
            };
            let (name, much) = match own {
                None => ("Empty project", "no tracks".to_string()),
                Some(t) => (
                    &*t.name,
                    match &t.sketch {
                        Some(k) => say::line(&crate::workspace::templates::counts(k)),
                        None => t.trouble.clone(),
                    },
                ),
            };
            let name = say::list([name, begins, &much]);
            let mut r = Row::new(stock_mark(At::Card(n)), name, Way::Stock(At::Card(n)));
            if let Some(t) = own {
                let tags = t.about.tags.join(", ");
                let told = t.about.text.trim_end_matches('.');
                r.about = say::list([told, &tags]);
            }
            r
        });
        let list = room("usual", Role::List, "New tracks begin like");
        s.list(page, &list, Kind::ALL.len(), usual, |k| {
            let like = match t.usual(k) {
                None => "plain".to_string(),
                Some(t) => match &t.sketch {
                    Some(k) => {
                        let first = k.lines.first().map_or("", |l| &l.name);
                        format!("like {first}")
                    }
                    None => t.trouble.clone(),
                },
            };
            let name = format!("{}, {like}", Kind::ALL[k].name());
            Row::new(stock_mark(At::Usual(k)), name, Way::Stock(At::Usual(k)))
        });
        if !t.gone.is_empty() {
            let list = room("deleted", Role::List, "Deleted templates");
            s.list(page, &list, t.gone.len(), gone, |n| {
                let name = t.gone[n].name.clone();
                Row::new(stock_mark(At::Gone(n)), name, Way::Stock(At::Gone(n)))
            });
        }
        let place = match t.at {
            At::Card(n) => flat(0, n),
            At::Usual(n) => flat(1, n),
            At::Gone(n) => flat(2, n),
        };
        Some(Focus::Key(match self.on_rows("template", &t.text, place, t.own) {
            true => stock_mark(t.at),
            false => "template search".into(),
        }))
    }

    // ------------------------------------------------ inside of a project

    /// In the place of the results of the browser.
    pub(super) fn tell_inside(&self, s: &mut Sheet, at: usize, i: &Inside) -> Focus {
        s.entry(at, "inside search", "Search in this project", &i.text);
        let parts: Vec<usize> = (0..i.rows.len())
            .filter(|n| i.entry_at(*n).is_some())
            .collect();
        let here = parts.iter().position(|n| *n == i.at);
        let list = room("inside", Role::List, format!("In {}", i.name));
        let all = s.list(at, &list, parts.len(), here, |k| {
            let n = parts[k];
            let e = i.entry_at(n).expect("a part");
            let marked = match i.marked.contains(&e.part) {
                true => "marked",
                false => "",
            };
            let name = say::list([&*e.name, &say::line(&e.about), group(i, n), marked]);
            Row::new(format!("inside {n}"), name, Way::Inside(n))
        });
        s.tree.nodes[all].about = match &i.trouble {
            Some(why) => why.clone(),
            None if i.reading() => "It is being read".into(),
            None => String::new(),
        };
        self.searched("inside", &i.text, i.at, parts.len())
    }

    // -------------------------------------------------------- small forms

    pub(super) fn tell_dialog(&self, s: &mut Sheet, f: &Dialog) -> Focus {
        let own = room("dialog", Role::Dialog, f.title.clone());
        let at = s.room(s.frame, &own);
        s.tree.nodes[at].state |= State::MODAL;
        let shows = f.shows.iter().map(|x| x.0.as_str());
        let finds = f.finds.iter().map(|x| x.0.as_str());
        let lines = f.lines.iter().map(String::as_str).chain(shows).chain(finds);
        let mut told: Vec<&str> = [f.step.as_str()].into_iter().chain(lines).collect();
        told.retain(|t| !t.is_empty());
        told.push(&f.note);
        s.tree.nodes[at].about = say::line(&told.join(" • "));
        for (n, i) in f.items.iter().enumerate() {
            let key = format!("item {n}");
            let rooms: Vec<Room> = vec![own.clone()];
            match &i.field {
                Field::Text {
                    text, hint, fresh, ..
                } => {
                    let caret = text.chars().count();
                    let k = s.caret(at, &key, &i.label, text, caret, *fresh);
                    s.tree.nodes[k].about = (*hint).into();
                    if n != f.at {
                        s.lead(k, Way::Item(n));
                    }
                }
                Field::Switch(on) => {
                    let c = Card::new(Role::Toggle, &*i.label, rooms).on(*on);
                    s.control(key, c, i.about.into(), Way::Item(n), None);
                }
                Field::Pick { choices, at } => {
                    let text = choices.get(*at).map_or("", |c| c);
                    let mut c = Card::new(Role::Spin, &*i.label, rooms).value(text);
                    c.steps = true;
                    s.control(key, c, i.about.into(), Way::Item(n), None);
                }
                Field::Live(l) => {
                    let c = match l.press {
                        Press::Flip(on) => Card::new(Role::Toggle, &*i.label, rooms.clone()).on(on),
                        Press::Do => Card::new(Role::Button, &*i.label, rooms.clone()),
                        Press::Choose => {
                            let mut c = Card::new(Role::Spin, &*i.label, rooms.clone());
                            c.steps = true;
                            c
                        }
                    };
                    s.control(key, c.value(&*l.value), i.about.into(), Way::Item(n), None);
                    for (name, x) in &l.levels {
                        self.plain_meter(s, &rooms, name, *x);
                    }
                }
            }
        }
        let live = f.purpose.live();
        for (n, (button, name)) in f.buttons().into_iter().enumerate() {
            let mut b = s.node(&format!("choice {n}"), Role::Button, name);
            b.about = match button {
                Button::Back => "Goes to the step before".into(),
                Button::Use if live => "Goes on, with everything as it is".into(),
                Button::Use => format!("Does what this form is for: {}", say::name(&f.title)),
                Button::Close if live => "Closes the form. What was chosen stays".into(),
                Button::Close => "Closes the form and changes nothing".into(),
            };
            s.put(at, b, Way::Choice(n));
        }
        Focus::Key(match f.at.checked_sub(f.items.len()) {
            Some(n) => format!("choice {n}"),
            None => format!("item {}", f.at),
        })
    }

    // ---------------------------------------------------- what a reader does

    /// The page itself gets the keys, and not what is beside it.
    fn front_keys(&mut self) {
        self.browser_takes_keys();
        self.browser.keys = false;
        self.focus_panel();
    }
    /// Go to one of these. False if it is something else.
    pub(super) fn front_go(&mut self, way: &Way) -> Result<bool> {
        match *way {
            Way::Search => {
                self.front_keys();
                (self.front.own, self.stock.own) = (false, false);
            }
            Way::Start(at) => {
                self.front_keys();
                self.start_go(at);
            }
            Way::Stock(at) => {
                self.front_keys();
                self.stock_go(at);
            }
            Way::Inside(n) => {
                self.browser_takes_keys();
                self.browser.keys = self.browser.shown == Some(browser::Place::Panel);
                self.inside_go(n)?;
            }
            Way::Item(n) => self.desk.dialog.as_mut().context(GONE)?.at = n,
            Way::Choice(n) => match &mut self.desk.dialog {
                Some(f) => f.at = f.items.len() + n.min(f.buttons().len() - 1),
                None => return Ok(false),
            },
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub(super) fn front_press(&mut self, way: &Way) -> Result<()> {
        match *way {
            Way::Start(_) => {
                self.front_go(way)?;
                self.start_key(start::Key::Use)
            }
            Way::Stock(at) => {
                let used = self.stock.at == at;
                self.front_go(way)?;
                match used {
                    true => self.stock_key(templates::Key::Use),
                    false => Ok(()),
                }
            }
            Way::Inside(n) => {
                let used = self.browser.inside.as_ref().is_some_and(|i| i.at == n);
                self.front_go(way)?;
                match used {
                    true => self.browser_key(browser::Key::Use(false)),
                    false => Ok(()),
                }
            }
            Way::Item(n) => {
                let f = self.desk.dialog.as_ref().context(GONE)?;
                match f.items.get(n).context(GONE)?.field {
                    Field::Text { .. } => self.front_go(way).map(drop),
                    _ => self.dialog_press(Spot::Row(n as u16), 1),
                }
            }
            _ => self.front_go(way).map(drop),
        }
    }
    /// One step up or down in a form.
    pub(super) fn front_step(&mut self, way: &Way, d: i32) -> Result<()> {
        let Way::Item(n) = *way else {
            bail!("This has no value")
        };
        let f = self.desk.dialog.as_ref().context(GONE)?;
        let text = matches!(f.items.get(n).context(GONE)?.field, Field::Text { .. });
        ensure!(!text, "This has no value");
        self.front_go(way)?;
        self.dialog_step(Step::Across(d))
    }
}
