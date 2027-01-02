// SPDX-License-Identifier: GPL-3.0-or-later
//! What a screen reader is shown: the windows, pages, lists and controls of
//! the program as plain data. The program makes one of these whenever something
//! that is spoken has changed, and only while somebody listens. The thread that
//! talks to the bus compares it with the last one and tells the difference.
use crate::lang::say;
use std::collections::HashMap;

/// What a thing is. The numbers are those of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Role {
    Dialog = 16,
    Frame = 23,
    Label = 29,
    List = 31,
    ListItem = 32,
    Tab = 37,
    Tabs = 38,
    Panel = 39,
    /// How far something has come.
    Progress = 42,
    Button = 43,
    Slider = 51,
    /// Steps through a few choices.
    Spin = 52,
    StatusBar = 54,
    Table = 55,
    Cell = 56,
    ColumnHead = 57,
    RowHead = 58,
    Toggle = 62,
    Tree = 65,
    Application = 75,
    Entry = 79,
    TreeItem = 91,
    /// A level that moves by itself.
    Level = 103,
}
impl Role {
    #[cfg(test)]
    pub const ALL: [Self; 23] = [
        Self::Dialog,
        Self::Frame,
        Self::Label,
        Self::List,
        Self::ListItem,
        Self::Tab,
        Self::Tabs,
        Self::Panel,
        Self::Button,
        Self::Slider,
        Self::Spin,
        Self::StatusBar,
        Self::Toggle,
        Self::Tree,
        Self::Application,
        Self::Entry,
        Self::TreeItem,
        Self::Progress,
        Self::Table,
        Self::Cell,
        Self::ColumnHead,
        Self::RowHead,
        Self::Level,
    ];
    /// The protocol's own word for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Dialog => "dialog",
            Self::Frame => "frame",
            Self::Label => "label",
            Self::List => "list",
            Self::ListItem => "list item",
            Self::Tab => "page tab",
            Self::Tabs => "page tab list",
            Self::Panel => "panel",
            Self::Button => "push button",
            Self::Slider => "slider",
            Self::Spin => "spin button",
            Self::StatusBar => "status bar",
            Self::Toggle => "toggle button",
            Self::Tree => "tree",
            Self::Application => "application",
            Self::Entry => "entry",
            Self::TreeItem => "tree item",
            Self::Progress => "progress bar",
            Self::Table => "table",
            Self::Cell => "table cell",
            Self::ColumnHead => "table column header",
            Self::RowHead => "table row header",
            Self::Level => "level bar",
        }
    }
}

/// How a thing is just now, with the places and words of the protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State(pub u64);
macro_rules! states {
    ($($name:ident = $bit:literal, $word:literal;)*) => {
        impl State {
            $(pub const $name: Self = Self(1 << $bit);)*
            /// Every state that is ever told, with its word.
            pub const WORDS: &'static [(Self, &'static str)] = &[$((Self::$name, $word)),*];
        }
    };
}
states! {
    ACTIVE = 1, "active";
    CHECKED = 4, "checked";
    COLLAPSED = 5, "collapsed";
    EDITABLE = 7, "editable";
    ENABLED = 8, "enabled";
    EXPANDABLE = 9, "expandable";
    EXPANDED = 10, "expanded";
    FOCUSABLE = 11, "focusable";
    FOCUSED = 12, "focused";
    MODAL = 16, "modal";
    PRESSED = 20, "pressed";
    SELECTABLE = 22, "selectable";
    SELECTED = 23, "selected";
    SENSITIVE = 24, "sensitive";
    SHOWING = 25, "showing";
    SINGLE_LINE = 26, "single-line";
    VISIBLE = 30, "visible";
    MANAGES = 31, "manages-descendants";
    CHECKABLE = 41, "checkable";
}
impl std::ops::BitOr for State {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}
impl std::ops::BitOrAssign for State {
    fn bitor_assign(&mut self, o: Self) {
        self.0 |= o.0;
    }
}
impl State {
    pub fn has(self, o: Self) -> bool {
        self.0 & o.0 == o.0
    }
    pub fn put(&mut self, o: Self, on: bool) {
        self.0 = if on { self.0 | o.0 } else { self.0 & !o.0 };
    }
    /// What nearly everything on the screen is.
    pub fn shown() -> Self {
        Self::ENABLED | Self::SENSITIVE | Self::SHOWING | Self::VISIBLE
    }
}

/// Where a value stands. A choice without a known range has both ends alike.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Number {
    pub low: f64,
    pub high: f64,
    pub step: f64,
    pub now: f64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    /// Counted in letters.
    pub caret: usize,
    /// All of it is replaced by what is typed.
    pub marked: bool,
}
/// What can be done to a thing without a number of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Press,
    Up,
    Down,
}
impl Act {
    pub fn name(self) -> &'static str {
        match self {
            Self::Press => "activate",
            Self::Up => "increment",
            Self::Down => "decrement",
        }
    }
    pub fn about(self) -> String {
        let text = match self {
            Self::Press => say("Does what a click does"),
            Self::Up => say("One step up"),
            Self::Down => say("One step down"),
        };
        text.into()
    }
}

/// What somebody at the other side wants of a thing.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Act(Act),
    Focus,
    Set(f64),
    /// The child at this place.
    Pick(usize),
    Write(String),
    /// Put letters in at a place.
    Insert(usize, String),
    /// Take the letters between two places out.
    Cut(usize, usize),
}

/// Stays the same as long as the thing is the same, wherever it is drawn.
pub type Id = u64;
/// The application itself.
pub const ROOT: Id = 0;

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: Id,
    pub role: Role,
    pub name: String,
    /// From the help.
    pub about: String,
    /// The value as it is spoken, such as "1.2 kilohertz".
    pub value: String,
    pub state: State,
    pub number: Option<Number>,
    pub text: Option<Text>,
    pub acts: Vec<Act>,
    /// Where it is on the screen, if it can be seen.
    pub area: Option<[i32; 4]>,
    pub parent: usize,
    pub children: Vec<usize>,
    /// Of a long list only the part around the selected item is made. This is
    /// the place of the first child that is, and how many there really are.
    pub first: usize,
    pub total: usize,
    /// Of a table: how many rows and columns it has, with its heads.
    pub grid: Option<[usize; 2]>,
    /// Of a cell or a head: its row and its column. The heads are in the first.
    pub cell: Option<[usize; 2]>,
    /// Its value goes by itself. It is there for who asks, and nobody is told
    /// of each change.
    pub moves: bool,
}
impl Node {
    pub fn new(id: Id, role: Role, name: impl Into<crate::lang::Said>) -> Self {
        Self {
            id,
            role,
            name: name.into().into(),
            about: String::new(),
            value: String::new(),
            state: State::shown(),
            number: None,
            text: None,
            acts: vec![],
            area: None,
            parent: 0,
            children: vec![],
            first: 0,
            total: 0,
            grid: None,
            cell: None,
            moves: false,
        }
    }
    /// How many children it has, with those that are not made.
    pub fn count(&self) -> usize {
        self.total.max(self.first + self.children.len())
    }
    /// Its selected child is of interest.
    pub fn selects(&self) -> bool {
        matches!(self.role, Role::List | Role::Tree | Role::Tabs | Role::Table)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    /// The code of the language that everything in it is in.
    pub speaks: String,
    /// Parents before their children. The first is the application.
    pub nodes: Vec<Node>,
    at: HashMap<Id, usize>,
}
impl Tree {
    pub fn new(name: impl Into<crate::lang::Said>) -> Self {
        Self {
            speaks: crate::lang::now().map_or("en", |t| &t.code).into(),
            nodes: vec![Node::new(ROOT, Role::Application, name)],
            at: HashMap::from([(ROOT, 0)]),
        }
    }
    /// Put a node under another. One with the same mark gets a mark of its own.
    pub fn add(&mut self, parent: usize, mut n: Node) -> usize {
        while self.at.contains_key(&n.id) {
            n.id = mix(n.id, 1);
        }
        let i = self.nodes.len();
        n.parent = parent;
        self.at.insert(n.id, i);
        self.nodes[parent].children.push(i);
        self.nodes.push(n);
        i
    }
    pub fn find(&self, id: Id) -> Option<usize> {
        self.at.get(&id).copied()
    }
    /// What has the focus.
    pub fn focus(&self) -> Option<usize> {
        self.nodes.iter().position(|n| n.state.has(State::FOCUSED))
    }
    /// The place of a node among its parent's children, with those that are
    /// not made.
    pub fn place(&self, i: usize) -> Option<usize> {
        let p = &self.nodes[self.nodes[i].parent];
        let k = p.children.iter().position(|c| *c == i)?;
        Some(p.first + k)
    }
    pub fn child(&self, i: usize, place: usize) -> Option<usize> {
        let n = &self.nodes[i];
        n.children.get(place.checked_sub(n.first)?).copied()
    }
    /// The cell or head of a table at this row and column, if it is made.
    pub fn cell(&self, table: usize, at: [usize; 2]) -> Option<usize> {
        let mut all = self.nodes[table].children.iter().copied();
        all.find(|c| self.nodes[*c].cell == Some(at))
    }
    /// The window that a node is in.
    pub fn frame(&self, mut i: usize) -> Option<usize> {
        while self.nodes[i].role != Role::Frame {
            if i == 0 {
                return None;
            }
            i = self.nodes[i].parent;
        }
        Some(i)
    }
}

/// A mark made of words, the same in every run.
pub fn mark(of: &str) -> Id {
    of.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| mix(h, b as u64))
}
/// The mark of a thing in another one.
pub fn within(parent: Id, own: Id) -> Id {
    mix(parent.rotate_left(17), own)
}
fn mix(h: u64, with: u64) -> u64 {
    (h ^ with).wrapping_mul(0x0100_0000_01b3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_of_the_same_name_keep_apart_and_long_lists_count_in_full() {
        let mut t = Tree::new("Test");
        let list = t.add(0, Node::new(mark("list"), Role::List, "List"));
        let a = t.add(list, Node::new(mark("x"), Role::ListItem, "A"));
        let b = t.add(list, Node::new(mark("x"), Role::ListItem, "B"));
        assert_ne!(t.nodes[a].id, t.nodes[b].id);
        assert_eq!(t.find(t.nodes[b].id), Some(b));
        t.nodes[list].first = 40;
        t.nodes[list].total = 200;
        assert_eq!((t.place(b), t.nodes[list].count()), (Some(41), 200));
        assert_eq!((t.child(list, 41), t.child(list, 3)), (Some(b), None));
        assert_eq!((t.frame(b), t.focus()), (None, None));
        t.nodes[b].state |= State::FOCUSED;
        assert_eq!(t.focus(), Some(b));
    }
}
