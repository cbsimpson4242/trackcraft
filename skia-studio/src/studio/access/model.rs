// SPDX-License-Identifier: GPL-3.0-or-later
//! Makes the tree that is shown to a screen reader out of what was drawn last
//! and of what the keys work on. `names.rs` tells about controls, `things.rs`
//! about lists, notes, clips and texts, and `act.rs` does what is asked of
//! them.
use super::{
    names::{room, Card, Room},
    things::Search,
    tree::{mark, within, Act, Id, Node, Number, Role, State, Text, Tree},
    *,
};
use std::collections::HashMap;

/// Rows of a list around the chosen one that are made. Shorter lists are made
/// in full.
const AROUND: usize = 60;

/// What a node stands for, so that something can be done to it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Way {
    /// Only told.
    None,
    /// A spot that can be pressed.
    Hit(Action),
    /// A control of a tool page, by its group and name, as its place changes
    /// with what else is there.
    Tool(&'static str, String),
    Track(usize),
    Folder(u16),
    Clip(usize, usize),
    Note(usize),
    /// An event of the audio clip.
    Event(usize),
    /// A row of the action palette, of the shortcuts, of the contents of the
    /// manual, and of the list of modules in the patch editor.
    Palette(usize),
    Shortcut(usize),
    Chapter(usize),
    Popup(usize),
    /// A link in the text of the help.
    Link(usize),
    /// An answer to a question, and a button of a text field.
    Choice(usize),
    /// The text that is being typed.
    Text,
    /// A step of a row on the page of a note effect.
    Step(usize, usize),
    /// A result of the browser, and a value in one of its columns.
    Found(usize),
    Value(usize, usize),
    /// A field of a form.
    Input(usize),
    /// A module of the patch, and what is on it.
    Module(u16, patch::At),
    /// A text or a frame on the canvas of the patch.
    Mark(patch::Mark),
    /// The point that the keys move in the window for drawn curves, and a
    /// picture beside it.
    Shape(usize),
    /// What the keys move in the window for wavetables: a place of the wave, or
    /// the level or phase of a harmonic.
    Mill(tables::Face, usize),
    /// A cycle of the table in that window.
    Cycle(usize),
    /// An automation clip of the lane that has the keys.
    Block(usize),
    /// A row of the stretch page, by its command.
    Stretch(&'static str),
    /// The search of the start page or the templates, and what they list.
    Search,
    Start(start::At),
    Stock(templates::At),
    /// A part of a project that is not open, by its row.
    Inside(usize),
    /// A field of a form over the pages.
    Item(usize),
    /// A point of a curve, by its time.
    Point(pictures::Line, u64),
    /// A marker that holds the time of an audio clip, by its place in the sound.
    Marker(u64),
    /// A cable of the patch: module and output, module and input.
    Cable(u16, u8, u16, u8),
    /// A zone of a sampler, and the column of its table, from one on.
    Zone(usize, usize),
    /// A marker of its recording, and a slice with the column of its table.
    Cut(sampler::Mark),
    Slice(usize, usize),
    /// The same of a point in the graph of a device.
    Band(usize, usize),
    /// The strip at the other end of a connection.
    Wire(wires::End),
}
/// Where a thing is that somebody wants something of.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spot {
    pub window: usize,
    pub pane: usize,
    pub way: Way,
}

/// How a window lies on the screen.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Lie {
    pub left: f32,
    pub top: f32,
    pub scale: f32,
}
impl Lie {
    fn of(self, [x, y, w, h]: [f32; 4]) -> [i32; 4] {
        let at = |x: f32| (x * self.scale).round() as i32;
        [
            (self.left + x * self.scale).round() as i32,
            (self.top + y * self.scale).round() as i32,
            at(w).max(1),
            at(h).max(1),
        ]
    }
}

/// Which node has the keys: a spot, or a node by its key.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Focus {
    Hit(Action),
    Key(String),
}

/// A tree in the making.
pub(super) struct Sheet {
    pub tree: Tree,
    pub ways: HashMap<Id, Spot>,
    /// Nodes by the marks of their keys.
    keys: HashMap<Id, usize>,
    /// The node of the window, and its mark.
    pub frame: usize,
    scope: String,
    /// That of what lies over the pages, of which there is one of each.
    top: String,
    window: usize,
    pane: usize,
    lie: Lie,
    pub focus: Option<usize>,
    /// Texts that the choices have shown so far.
    shown: Shown,
    /// What can be pressed, and the node that tells of it, if any does.
    pub met: Vec<Met>,
    /// Spots that belong to a thing that is told later, or is told already: by
    /// their number, with its mark on this page or over the pages, and whether
    /// it lies where they do.
    owned: Vec<(usize, [Id; 2], bool)>,
    /// The transport lies around the parts of the window that is told.
    apart: bool,
    /// So do the pages to choose from.
    paged: bool,
    /// Only what is in this part of the window counts as told.
    pub lone: bool,
}
/// A spot of a window, by the number of the window and of the pane. What lies
/// around the panes has none.
#[derive(Clone, Copy, Debug)]
pub(super) struct Met {
    pub window: usize,
    pub pane: Option<usize>,
    pub hit: Hit,
    pub node: Option<usize>,
}
pub(super) type Shown = HashMap<Id, Vec<String>>;
impl Sheet {
    fn new(shown: Shown) -> Self {
        Self {
            tree: Tree::new("TrackCraft"),
            ways: HashMap::new(),
            keys: HashMap::new(),
            frame: 0,
            scope: String::new(),
            top: String::new(),
            window: 0,
            pane: 0,
            lie: Lie::default(),
            focus: None,
            shown,
            met: vec![],
            owned: vec![],
            apart: false,
            paged: false,
            lone: false,
        }
    }
    pub fn mark(&self, key: &str) -> Id {
        mark(&format!("{scope}{key}", scope = self.scope))
    }
    pub fn known(&self, key: &str) -> Option<usize> {
        let own = self.keys.get(&self.mark(key));
        let top = || self.keys.get(&mark(&format!("{top}{key}", top = self.top)));
        own.or_else(|| top().filter(|_| !self.lone)).copied()
    }
    /// A fader is in a row of the arrangement or on a strip of the mixer. It
    /// has a mark of its own in each, as readers remember where a thing was.
    fn add(&mut self, parent: usize, mut n: Node) -> usize {
        let key = n.id;
        n.id = within(self.tree.nodes[parent].id, key);
        let i = self.tree.add(parent, n);
        self.keys.entry(key).or_insert(i);
        i
    }
    /// The panel or list with this key, made under `parent` if it is new.
    pub fn room(&mut self, parent: usize, r: &Room) -> usize {
        self.known(&r.key).unwrap_or_else(|| {
            let id = self.mark(&r.key);
            self.add(parent, Node::new(id, r.role, r.name.clone()))
        })
    }
    pub fn rooms(&mut self, all: &[Room]) -> usize {
        all.iter().fold(self.frame, |at, r| self.room(at, r))
    }
    pub fn node(&self, key: &str, role: Role, name: impl Into<crate::lang::Said>) -> Node {
        Node::new(self.mark(key), role, name)
    }
    pub fn put(&mut self, parent: usize, mut n: Node, way: Way) -> usize {
        n.name = n.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if way != Way::None && n.acts.is_empty() {
            n.acts = vec![Act::Press];
        }
        if way != Way::None {
            n.state |= State::FOCUSABLE;
        }
        let i = self.add(parent, n);
        let spot = Spot {
            window: self.window,
            pane: self.pane,
            way,
        };
        self.ways.insert(self.tree.nodes[i].id, spot);
        i
    }
    /// A list with `count` rows, of which `at` is chosen. A long one is made
    /// only around that. The rows are made by `f`, with a key of their own.
    pub fn list(
        &mut self,
        parent: usize,
        r: &Room,
        count: usize,
        at: Option<usize>,
        f: impl FnMut(usize) -> Row,
    ) -> usize {
        self.list_near(parent, r, count, at, at.unwrap_or(0), f)
    }
    /// The same with the rows around `near`, if there are many.
    pub fn list_near(
        &mut self,
        parent: usize,
        r: &Room,
        count: usize,
        at: Option<usize>,
        near: usize,
        mut f: impl FnMut(usize) -> Row,
    ) -> usize {
        let list = self.room(parent, r);
        let (mut from, mut to) = (0, count);
        if count > 2 * AROUND {
            let mid = near.min(count - 1);
            (from, to) = (mid.saturating_sub(AROUND), (mid + AROUND).min(count));
            self.tree.nodes[list].state |= State::MANAGES;
        }
        self.tree.nodes[list].first = from;
        self.tree.nodes[list].total = count;
        for i in from..to {
            let row = f(i);
            let mut n = self.node(&row.key, row.role, row.name);
            n.about = row.about;
            n.state |= State::SELECTABLE;
            n.state.put(State::SELECTED, row.chosen || at == Some(i));
            if row.off {
                n.state.put(State::ENABLED | State::SENSITIVE, false);
            }
            if let Some(folded) = row.folded {
                fold(&mut n, folded);
            }
            if row.steps {
                n.acts = vec![Act::Press, Act::Up, Act::Down];
            }
            self.put(list, n, row.way);
        }
        list
    }
    /// Which of `count` rows are made, if there are many, around the chosen one.
    pub fn around(&self, count: usize, at: usize) -> std::ops::Range<usize> {
        if count <= 2 * AROUND {
            return 0..count;
        }
        let mid = at.min(count - 1);
        mid.saturating_sub(AROUND)..(mid + AROUND).min(count)
    }
    /// A table with heads above and at the left. `cols` and `rows` are those
    /// that are made, by their places, and `of` is how many there are. Cells
    /// are made by `f`, with a key of their own. A head of a row can stand for
    /// all of it.
    pub fn table(
        &mut self,
        parent: usize,
        r: &Room,
        cols: &[(usize, &'static str)],
        rows: Vec<(usize, Row)>,
        of: [usize; 2],
        mut f: impl FnMut(usize, usize) -> Option<Row>,
    ) -> usize {
        let table = self.room(parent, r);
        self.tree.nodes[table].grid = Some([of[0] + 1, of[1] + 1]);
        if rows.len() * (cols.len() + 1) > 4 * AROUND {
            self.tree.nodes[table].state |= State::MANAGES;
        }
        let put = |s: &mut Self, at: [usize; 2], role: Role, row: Row| {
            let mut n = s.node(&row.key, role, row.name);
            (n.about, n.cell) = (row.about, Some(at));
            if row.way != Way::None {
                n.state |= State::SELECTABLE;
                n.state.put(State::SELECTED, row.chosen);
            }
            if row.off {
                n.state.put(State::ENABLED | State::SENSITIVE, false);
            }
            if row.steps {
                n.acts = vec![Act::Press, Act::Up, Act::Down];
            }
            s.put(table, n, row.way);
        };
        for (c, name) in cols {
            let key = format!("{} column {c}", r.key);
            put(self, [0, c + 1], Role::ColumnHead, Row::new(key, crate::lang::say(name).into(), Way::None));
        }
        for (i, head) in rows {
            put(self, [i + 1, 0], Role::RowHead, head);
            for (c, _) in cols {
                if let Some(cell) = f(i, *c) {
                    put(self, [i + 1, c + 1], Role::Cell, cell);
                }
            }
        }
        table
    }
    /// A field that text is typed into.
    pub fn entry(&mut self, parent: usize, key: &str, name: impl Into<crate::lang::Said>, text: &str) -> usize {
        let caret = text.chars().count();
        self.caret(parent, key, name, text, caret, false)
    }
    pub fn caret(
        &mut self,
        parent: usize,
        key: &str,
        name: impl Into<crate::lang::Said>,
        text: &str,
        caret: usize,
        marked: bool,
    ) -> usize {
        let mut n = self.node(key, Role::Entry, name);
        n.state |= State::EDITABLE;
        n.state.put(State::SINGLE_LINE, !text.contains('\n'));
        n.text = Some(Text {
            text: text.into(),
            caret,
            marked,
        });
        self.put(parent, n, Way::Text)
    }
    /// Something else is done with a node than was said when it was made.
    pub fn lead(&mut self, i: usize, way: Way) {
        if let Some(spot) = self.ways.get_mut(&self.tree.nodes[i].id) {
            spot.way = way;
        }
    }
    /// Text that is only read.
    pub fn label(&mut self, parent: usize, key: &str, text: impl Into<crate::lang::Said>) -> usize {
        let n = self.node(key, Role::Label, text);
        self.put(parent, n, Way::None)
    }
    fn place(&mut self, i: usize, h: &Hit) {
        let area = self.lie.of([h.x, h.y, h.w, h.h]);
        self.tree.nodes[i].area.get_or_insert(area);
    }
    /// Where a part of the window is on the screen.
    pub fn area_of(&self, area: [f32; 4]) -> [i32; 4] {
        self.lie.of(area)
    }
    /// A text that stands somewhere in the window.
    pub fn written(&mut self, parent: usize, key: &str, text: &str, area: [f32; 4]) -> usize {
        let i = self.label(parent, key, text.to_string());
        self.tree.nodes[i].area = Some(self.lie.of(area));
        i
    }
    /// Say where a node is that was made before its spot came, if there is one.
    fn found(&mut self, key: &str, h: &Hit) -> Option<usize> {
        let i = self.known(key)?;
        self.place(i, h);
        Some(i)
    }
    fn meet(&mut self, h: &Hit, node: Option<usize>) {
        self.met.push(Met {
            window: self.window,
            pane: None,
            hit: *h,
            node,
        });
    }
    /// The spot that was met last belongs to the thing with this key.
    fn belongs(&mut self, key: &str, lies: bool) {
        let marks = [self.mark(key), mark(&format!("{}{key}", self.top))];
        self.owned.push((self.met.len() - 1, marks, lies));
    }
    /// Everything of a window is told: find what its spots belong to.
    fn settle(&mut self) {
        for (k, marks, lies) in std::mem::take(&mut self.owned) {
            let Some(i) = marks.iter().find_map(|m| self.keys.get(m)).copied() else {
                continue;
            };
            let h = self.met[k].hit;
            self.met[k].node = Some(i);
            if lies && self.tree.nodes[i].area.is_none() {
                self.place(i, &h);
            }
        }
    }
    /// A number for one of the texts that a control can show: the one that it
    /// begins with, or else its place among those that it has shown.
    fn place_of(&mut self, id: Id, text: &str) -> f64 {
        if let Some(n) = say::leading(text) {
            return n;
        }
        let seen = self.shown.entry(id).or_default();
        let at = seen.iter().position(|t| t == text).unwrap_or_else(|| {
            seen.push(text.into());
            seen.len() - 1
        });
        at as f64
    }
    pub fn control(
        &mut self,
        key: String,
        mut c: Card,
        about: String,
        way: Way,
        h: Option<&Hit>,
    ) -> usize {
        let parent = self.rooms(&c.rooms);
        let mut n = self.node(&key, c.role, c.name);
        n.about = about;
        n.number = c.number;
        match c.role {
            // Nobody asks a button for a value, or a switch for more than
            // whether it is on.
            Role::Toggle => {}
            Role::Slider | Role::Spin => {
                if c.value.is_empty() || c.value == "—" {
                    c.value = say("none").into();
                }
                if n.number.is_none() {
                    // A choice. It needs a number that changes with it, or it
                    // would not be spoken.
                    n.number = Some(Number {
                        now: self.place_of(n.id, &c.value),
                        ..Number::default()
                    });
                }
                n.value = c.value;
            }
            _ if !c.value.is_empty() => n.name = told!("{name}, {value}", name = n.name, value = c.value),
            _ => {}
        }
        n.acts = match c.steps {
            true => vec![Act::Press, Act::Up, Act::Down],
            false => vec![Act::Press],
        };
        if let Some(on) = c.on {
            n.state |= State::CHECKABLE;
            n.state.put(State::CHECKED | State::PRESSED, on);
        }
        let head = matches!(c.role, Role::Cell | Role::ColumnHead | Role::RowHead);
        if head || matches!(c.role, Role::ListItem | Role::TreeItem | Role::Tab) {
            n.state |= State::SELECTABLE;
            n.state.put(State::SELECTED, c.chosen);
        }
        if let Some(folded) = c.folded {
            fold(&mut n, folded);
        }
        if c.cell.is_some() {
            (n.cell, self.tree.nodes[parent].grid) = (c.cell, Some(c.grid));
        }
        let i = self.put(parent, n, way);
        if let Some(h) = h {
            self.place(i, h);
        }
        i
    }
}
fn fold(n: &mut Node, folded: bool) {
    n.state |= State::EXPANDABLE;
    n.state.put(State::COLLAPSED, folded);
    n.state.put(State::EXPANDED, !folded);
}
/// A row of a list.
pub(super) struct Row {
    pub key: String,
    pub role: Role,
    pub name: String,
    pub about: String,
    pub way: Way,
    pub chosen: bool,
    pub off: bool,
    pub folded: Option<bool>,
    /// It goes up and down.
    pub steps: bool,
}
impl Row {
    pub fn new(key: String, name: String, way: Way) -> Self {
        Self {
            key,
            role: Role::ListItem,
            name,
            about: String::new(),
            way,
            chosen: false,
            off: false,
            folded: None,
            steps: false,
        }
    }
}

impl Studio {
    /// Everything that is on show, and what each part of it stands for.
    /// `active` says that this program has the keyboard.
    pub(super) fn access_tree(&mut self, active: bool) -> (Tree, HashMap<Id, Spot>) {
        let sheet = self.access_sheet(active);
        (sheet.tree, sheet.ways)
    }
    /// The same, with where all of it was found.
    pub(super) fn access_sheet(&mut self, active: bool) -> Sheet {
        let mut sheet = Sheet::new(std::mem::take(&mut self.access.shown));
        self.access.lines.take();
        let seat = self.shown_seat();
        let before = self.shown_at();
        for (w, id) in self.window_ids().into_iter().enumerate() {
            let Some(seen) = self.shown_window(w) else {
                continue;
            };
            let here = w == seat.0;
            let mut n = Node::new(
                mark(&format!("window {id}")),
                Role::Frame,
                self.window_label(id),
            );
            n.state.put(State::ACTIVE, here && active);
            n.area = Some(seen.area);
            sheet.frame = sheet.tree.add(0, n);
            sheet.window = w;
            sheet.lie = Lie {
                left: seen.area[0] as f32,
                top: seen.area[1] as f32,
                scale: seen.scale,
            };
            sheet.top = format!("{id}/top/");
            let from = sheet.tree.nodes.len();
            let mut outside = None;
            // A question is in the window with the keys alone. All else that
            // lies over the pages stays where it was opened.
            let d = &mut self.desk;
            let away = (
                d.ask.take_if(|_| !here),
                d.dialog.take_if(|_| !here),
                d.help.tour.take_if(|_| !here),
            );
            let front = (w, self.shown_front(w));
            self.shown_sit(front);
            sheet.pane = front.1;
            sheet.scope = sheet.top.clone();
            let over = self.tell_over(&mut sheet, here);
            let mut over = over.filter(|_| here);
            let frame = sheet.frame;
            let mut parts = vec![frame; seen.panes];
            let around = self.shown_over(w);
            sheet.apart = around.iter().any(|h| h.action == Action::Play);
            let page = |h: &Hit| matches!(h.action, Action::Window(windows::Part::Page(_)));
            sheet.paged = around.iter().any(page);
            for (p, part) in parts.iter_mut().enumerate() {
                // Parts of a window one above the other hold things of the same
                // name, so each of them is a group.
                let hits = self.shown_hits(w, p);
                if seen.panes > 1 && !hits.is_empty() {
                    let name = told!("Part {number} of {panes}", number = p + 1, panes = seen.panes);
                    let n = Node::new(mark(&format!("part {id} {p}")), Role::Panel, name);
                    *part = sheet.tree.add(frame, n);
                }
                sheet.frame = *part;
                let first = sheet.met.len();
                sheet.pane = p;
                sheet.scope = format!("{id}/{p}/");
                let page = match self.shown_page(w, p) {
                    true => self.tell_page(&mut sheet, &hits),
                    false => Default::default(),
                };
                self.tell_strands(&mut sheet, &hits);
                self.tell_opened(&mut sheet, &hits);
                if (w, p) != front {
                    self.tell_found(&mut sheet);
                }
                if (w, p) == seat {
                    let own = self.tell_focus(&mut sheet, page);
                    let own = self.assigned(&hits).or(own);
                    let own = over.take().or(own);
                    // The bar of pinned commands lies around the panes, where
                    // there is more than one.
                    let bar = |h: &Hit| matches!(h.action, Action::Pins(_));
                    let pins = matches!(own, Some(Focus::Hit(Action::Pins(_))));
                    let pins = pins && !hits.iter().any(bar);
                    outside = own.clone().filter(|_| pins);
                    self.tell(&mut sheet, &hits, (!pins).then_some(own));
                } else {
                    self.tell(&mut sheet, &hits, None);
                }
                for m in &mut sheet.met[first..] {
                    m.pane = Some(p);
                }
            }
            sheet.frame = frame;
            // What lies around the panes.
            self.shown_sit(front);
            sheet.pane = front.1;
            sheet.scope = sheet.top.clone();
            if !around.is_empty() {
                self.tell(&mut sheet, &around, outside.map(Some));
            }
            if here {
                self.tell_status(&mut sheet);
            }
            sheet.settle();
            for (p, part) in parts.into_iter().enumerate() {
                (sheet.scope, sheet.frame) = (format!("{id}/{p}/"), part);
                let hits = self.shown_hits(w, p);
                self.tell_meters(&mut sheet, &hits);
                self.tell_wires(&mut sheet, &hits);
            }
            sheet.frame = frame;
            sheet.scope = sheet.top.clone();
            self.tell_meters(&mut sheet, &around);
            self.tell_words(&mut sheet, w, from);
            let d = &mut self.desk;
            d.ask = away.0.or(d.ask.take());
            d.dialog = away.1.or(d.dialog.take());
            d.help.tour = away.2.or(d.help.tour.take());
        }
        self.shown_sit(before);
        self.access.search.borrow_mut().retain_mut(Search::again);
        sheet.focus = self.access.near.focus(&sheet.tree, sheet.focus);
        if let Some(i) = sheet.focus {
            let n = &mut sheet.tree.nodes[i];
            n.state |= State::FOCUSABLE;
            n.state.put(State::FOCUSED, active);
        }
        self.access.shown = std::mem::take(&mut sheet.shown);
        order::order(&mut sheet.tree);
        sheet
    }
    /// The node that was made for a spot already, by its key.
    fn made(&self, a: Action) -> Option<String> {
        Some(match a {
            Select(i) if !self.layout.mixing() => format!("track {i}"),
            Clip(i, j) => format!("clip {i} {j}"),
            Action::Arrange(arrange::Part::Folder(i)) => {
                let session::folders::Row::Folder(k) = self.arrange.rows.get(i)?.row else {
                    return None;
                };
                format!("folder {id}", id = self.now.session.folders.get(k)?.id)
            }
            Action::Arrange(arrange::Part::Takes(takes::Part::Take(i, j, k))) => {
                format!("take {i} {j} {k}")
            }
            Overlay(spot) => self.tell_place(spot)?,
            Action::Command(i) => self.stretch_made(i as usize)?,
            Action::Pins(part) => format!("pin {part:?}"),
            Action::Touch(touch::Part::Ring(n)) => format!("ring {n}"),
            Action::Rows(rows::Part::Cell(r, s)) => format!("step {r} {s}"),
            Action::Start(part) => self.start_made(part)?,
            Action::Stock(part) => self.stock_made(part)?,
            Action::Library(part) => match part {
                browser::Part::Row(n) if self.browser.inside.is_some() => {
                    let i = self.browser.inside.as_ref()?;
                    format!("inside {top}", top = i.top + n as usize)
                }
                browser::Part::Field if self.browser.inside.is_some() => "inside search".into(),
                browser::Part::Row(n) => format!("found {top}", top = self.browser.top + n as usize),
                browser::Part::Field => "found search".into(),
                browser::Part::Input(n) => format!("input {n}"),
                browser::Part::Value(k, n) => {
                    let top = self.browser.values.get(k as usize)?.1;
                    format!("value {k} {top}", top = top + n as usize)
                }
                _ => return None,
            },
            Action::Curves(curves::Part::Row(n)) => {
                let top = self.desk.board.as_ref()?.top.get();
                format!("picture {what}", what = top * curves::COLUMNS + n as usize)
            }
            Action::Tables(tables::Part::Row(n)) => {
                let top = self.desk.bench.as_ref()?.top.get();
                format!("table {}", top * curves::COLUMNS + n as usize)
            }
            Action::Help(help::Part::Row(n)) => {
                let top = self.desk.help.manual.as_ref()?.top;
                format!("chapter {top}", top = top + n as usize)
            }
            Action::Help(help::Part::Link(n)) => format!("link {n}"),
            Action::Cell(i) => {
                let page = self.inst()?.page;
                use InstrumentPage::{Mixer, PadStretch, Pads};
                let pads = matches!(page, Pads | Mixer | PadStretch);
                (!pads).then(|| format!("zone {i}"))?
            }
            Action::Nest(nest::Part::Row(i)) => format!("device row {i}"),
            _ => return None,
        })
    }
    /// One pane. The view that it has is in its place. `focus` is given for
    /// the one with the keys.
    fn tell(&self, s: &mut Sheet, hits: &[Hit], focus: Option<Option<Focus>>) {
        let v = self.view();
        let lists = hits
            .iter()
            .any(|h| h.action == Action::Arrange(arrange::Part::Field));
        if lists {
            self.tell_tracks(s, hits);
        }
        let keys = focus.is_some();
        let focus = focus.flatten();
        let field = hits.iter().find(|h| h.action == Action::Arrange(arrange::Part::Field));
        let below = field.map_or(f32::MAX, |f| f.y + f.h);
        let strips = |h: &Hit| {
            matches!(h.action, Volume(_) | Pan(_) | Mute(_) | Solo(_))
                && self.mixer_shown()
                && h.y >= below
        };
        for h in hits {
            let a = h.action;
            if let Some(i) = self.made(a).and_then(|key| s.found(&key, h)) {
                s.meet(h, Some(i));
                continue;
            }
            let Some(mut c) = self.card(&v, a).or_else(|| self.spot_card(&v, a)) else {
                let ground = self.grounds(a);
                let node = ground.as_ref().map(|g| s.rooms(&g.0));
                s.meet(h, node);
                if let (Some((_, true)), Some(m)) = (&ground, s.met.last()) {
                    s.place(m.node.unwrap_or(0), h);
                }
                if let Some((key, lies)) = self.pictured(a) {
                    s.belongs(&key, lies);
                }
                continue;
            };
            if a == Action::Master && self.mixer_shown() && h.y > crate::workspace::TOP {
                c.rooms = self.strip_room(self.mixer.strips.len());
            }
            // Where the transport lies around the parts of a window, a part can
            // have tools of its own.
            if s.scope != s.top && s.apart && c.rooms.first().is_some_and(|r| r.key == "bar") {
                c.rooms = vec![room("tools above", Role::Panel, "Tools")];
            }
            // Where the pages are chosen around the parts, one that stands on a
            // page is a button of it.
            if s.scope != s.top && s.paged && c.rooms.first().is_some_and(|r| r.key == "pages") {
                (c.rooms, c.role) = (vec![self.page_room()], Role::Button);
            }
            if let Some(i) = s.keys.get(&s.mark(&self.control_key(a))) {
                // The same in a second place.
                let i = *i;
                // It lies where its name says: the fader of a track on the strip
                // of the mixer below, and not beside the name of the track.
                if strips(h) {
                    s.tree.nodes[i].area = None;
                    s.place(i, h);
                }
                s.meet(h, Some(i));
                continue;
            }
            let i = self.tell_control(s, a, c, Some(h));
            s.meet(h, Some(i));
            if focus == Some(Focus::Hit(a)) {
                s.focus.get_or_insert(i);
            }
        }
        match focus {
            Some(Focus::Key(key)) => s.focus = s.known(&key),
            // It is out of view, and still has the keys.
            Some(Focus::Hit(a)) if s.focus.is_none() => {
                let made = self.made(a).and_then(|key| s.known(&key));
                s.focus = made.or_else(|| {
                    let c = self.card(&v, a).or_else(|| self.spot_card(&v, a))?;
                    Some(self.tell_control(s, a, c, None))
                });
            }
            _ => {}
        }
        if keys && s.focus.is_none() {
            // Nothing in particular: the page itself.
            let page = self.page_room();
            let i = s.rooms(&[page]);
            s.focus = Some(i);
        }
    }
    fn tell_control(&self, s: &mut Sheet, a: Action, c: Card, h: Option<&Hit>) -> usize {
        let way = match a {
            Tool(i) => match self.panel.tools.get(i) {
                Some(t) => Way::Tool(t.group, t.label.to_string()),
                None => Way::None,
            },
            a => Way::Hit(a),
        };
        let row = self.row_words(a).map(|r| r.1);
        let own = row.or_else(|| names::brief(a).map(|t| say(t).into()));
        let mut about = match own {
            Some(text) => text,
            None if !c.about.is_empty() => c.about.clone(),
            None => self.about(&self.help_of(a)),
        };
        if let Some(more) = self.aside(a) {
            if !about.is_empty() && !about.ends_with(['.', '!', '?']) {
                about.push('.');
            }
            about = told!("{about} Lowering it {more}.", about, more).trim().into();
        }
        let moved = self.moved_by(a);
        if !moved.by.is_empty() {
            if !about.is_empty() && !about.ends_with(['.', '!', '?']) {
                about.push('.');
            }
            about = format!("{about} {}", moved.by).trim().into();
        }
        let i = s.control(self.control_key(a), c, about, way, h);
        // What the song moves is asked for, as a meter is.
        s.tree.nodes[i].moves = (moved.alone || a == Seek) && self.sounding().is_some();
        i
    }
    /// What the node of a control goes by.
    fn control_key(&self, a: Action) -> String {
        match a {
            Tool(i) if i < self.panel.tools.len() => {
                let t = &self.panel.tools[i];
                format!("tool {}/{}", t.group, t.label)
            }
            _ => self.made(a).unwrap_or_else(|| format!("{a:?}")),
        }
    }
    /// What a tool does when it is lowered, if it does not go back a step.
    fn aside(&self, a: Action) -> Option<&'static str> {
        let Tool(i) = a else { return None };
        let t = self.panel.tools.get(i)?;
        controls::find(self.sheet()?, t.group, &t.label)?.aside()
    }
    fn tell_status(&self, s: &mut Sheet) {
        let bar = s.rooms(&[room("status", Role::StatusBar, "Status")]);
        let text = say::status(&self.status);
        let rooms = [room("status", Role::StatusBar, "Status")];
        if !self.tell_work(s, &rooms) && !text.is_empty() {
            s.label(bar, "status text", &text);
        }
        let state = self.transport();
        s.label(bar, "transport state", state);
    }
    /// Playing, recording or stopped.
    pub(super) fn transport(&self) -> &'static str {
        match () {
            _ if self.capturing() || self.live.taping() => "Recording",
            _ if self.play.is_some() => "Playing",
            _ => "Stopped",
        }
    }
    /// What a row of the inspector is called and what it is, for a screen reader
    /// and for the note beside the pointer alike.
    pub fn row_words(&self, a: Action) -> Option<(String, String)> {
        let Action::Inspect(inspector::Part::Row(n)) = a else {
            return None;
        };
        let r = self.inspector.rows.get(n)?;
        let about = match names::field(r.field) {
            Some(text) => say(text).into(),
            None => self.about(&self.help_of(a)),
        };
        Some((r.label.show().trim().into(), about))
    }
    /// What the help says about a thing in a sentence or two. The texts are
    /// long, and are looked up once.
    pub(super) fn about(&self, place: &help::Place) -> String {
        let mut kept = self.access.about.borrow_mut();
        let stamp = self.help_stamp();
        if kept.0 != stamp {
            *kept = (stamp, HashMap::new());
        }
        let key = (place.topic.clone(), place.row.clone());
        let new = || self.help_words(place);
        kept.1.entry(key).or_insert_with(new).clone()
    }
}
