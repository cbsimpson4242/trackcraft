// SPDX-License-Identifier: GPL-3.0-or-later
//! For tests: what a window shows and a screen reader is not told, or is told
//! badly. It compares the texts and the spots that were drawn with the tree.
//! `windows_told_tests.rs` goes through all that there is to show.
use super::{
    model::Sheet,
    tree::{Node, Role, State, Tree},
    *,
};
use crate::paint::marks::{From, Mark};
use skia_safe::Rect;

/// Something that is shown and not told as it should be.
#[derive(Clone, Debug)]
pub struct Hole {
    /// What is wrong, which is the same wherever it is.
    pub kind: String,
    pub what: String,
}
/// A text that can be seen, in the points of its window.
pub struct Seen {
    pub text: String,
    pub at: Rect,
    pub from: From,
    /// Something was laid over the page after it was written.
    pub behind: bool,
}
fn common(a: &Rect, b: &Rect) -> Rect {
    let mut c = *a;
    match c.intersect(*b) {
        true => c,
        false => Rect::default(),
    }
}
fn holds(a: &Rect, b: &Rect) -> bool {
    let s = 0.5;
    a.left <= b.left + s && a.top <= b.top + s && a.right >= b.right - s && a.bottom >= b.bottom - s
}
/// The texts of a picture that are not covered by something drawn later. What
/// had no room is given in full.
pub fn texts(all: &[Mark]) -> Vec<Seen> {
    let mut out: Vec<Seen> = vec![];
    let mut short: Vec<(&str, &str)> = vec![];
    for m in all {
        match m {
            Mark::Over => out.iter_mut().for_each(|s| s.behind = true),
            Mark::Short(whole, rest, _) => short.push((whole, rest)),
            Mark::Fill(f) => out.retain(|s| {
                let c = common(&s.at, f);
                // Too little of it looks out to be read.
                !holds(f, &s.at) && c.width() * c.height() < s.at.width() * s.at.height() * 0.4
            }),
            Mark::Text { text, ink, seen, from } => {
                let on = common(ink, seen);
                if on.width() < ink.width() * 0.5 || on.height() < ink.height() * 0.5 {
                    continue;
                }
                let whole = short.iter().rev().find(|s| s.1 == text);
                out.push(Seen {
                    text: whole.map_or(text.as_str(), |s| s.0).into(),
                    at: on,
                    from,
                    behind: false,
                });
            }
        }
    }
    out
}
/// The words of a text, as they are said.
pub fn words(text: &str) -> Vec<String> {
    let text = say::line(&say::value(&text.replace('−', "-")));
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '-' | '%' | '#' | '\''))
        .map(|w| w.trim_matches(['.', '\'']).trim_end_matches('-').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}
/// All that is said of a node.
fn said(n: &Node) -> Vec<String> {
    let mut all = words(&n.name);
    for more in [&n.value, &n.about] {
        all.extend(words(more));
    }
    if let Some(t) = &n.text {
        all.extend(words(&t.text));
    }
    all
}
fn short(from: From) -> String {
    let file = from.file().rsplit("src/").next().unwrap_or_default();
    format!("{file}:{}", from.line())
}
/// Names of things without their numbers.
fn bare(a: &Action) -> String {
    let text = format!("{a:?}");
    let mut out = String::new();
    for c in text.chars() {
        match c {
            c if c.is_ascii_digit() => {
                if !out.ends_with('#') {
                    out.push('#');
                }
            }
            c => out.push(c),
        }
    }
    out
}
fn path(t: &Tree, mut i: usize) -> String {
    let mut all = vec![];
    while i != 0 {
        all.push(format!("{} {:?}", t.nodes[i].role.word(), t.nodes[i].name));
        i = t.nodes[i].parent;
    }
    all.reverse();
    all.split_first().map_or(String::new(), |(_, rest)| rest.join(" > "))
}

impl Studio {
    /// Draw from now on as if somebody listened.
    pub fn access_listen(&mut self) {
        self.access.reading = true;
    }
    /// Make the tree, and say how much is in it.
    pub fn access_made(&mut self) -> usize {
        self.access_sheet(true).tree.nodes.len()
    }
}
/// Looks at one window after it was drawn.
pub struct Judge {
    sheet: Sheet,
    told: Vec<Vec<String>>,
}
impl Judge {
    pub fn new(a: &mut Studio) -> Self {
        let sheet = a.access_sheet(true);
        let told = sheet.tree.nodes.iter().map(said).collect();
        Self { sheet, told }
    }
    /// What has the focus: its mark, and where it is in words.
    pub fn place(&self) -> Option<(String, String)> {
        let i = self.sheet.focus?;
        let t = &self.sheet.tree;
        Some((format!("{:?}", t.nodes[i].id), path(t, i)))
    }
    /// Where the window shows what has the focus: left, top, width and height.
    pub fn spot(&self) -> Option<[i32; 4]> {
        self.sheet.tree.nodes[self.sheet.focus?].area
    }
    /// What can be on, chosen or open: what it is, whether it is so, and where.
    pub fn switches(&self, w: usize) -> Vec<(String, [bool; 4], Hit)> {
        let t = &self.sheet.tree;
        let own = self.sheet.met.iter().filter(|m| m.window == w);
        let all = own.filter_map(|m| Some((&t.nodes[m.node?], m.hit)));
        let signs = [State::PRESSED, State::CHECKED, State::SELECTED, State::EXPANDED];
        all.map(|(n, h)| (format!("{:?}", h.action), signs.map(|s| n.state.has(s)), h)).collect()
    }
    /// The controls of a window: what each is, its role and where it is drawn.
    pub fn controls(&self, w: usize) -> Vec<(String, String, Hit)> {
        let t = &self.sheet.tree;
        let own = self.sheet.met.iter().filter(|m| m.window == w);
        let own: Vec<_> = own.collect();
        // What lies under a panel or its shade is out of reach.
        let under = |k: usize, h: &Hit| {
            let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
            own[k + 1..].iter().map(|m| m.hit).any(|o| {
                let on = x >= o.x && x < o.x + o.w && y >= o.y && y < o.y + o.h;
                on && o.action != h.action && o.w * o.h > h.w * h.h
            })
        };
        let all = own.iter().enumerate().filter(|(k, m)| !under(*k, &m.hit));
        let all = all.filter_map(|(_, m)| Some((m.node?, m.hit)));
        let used = |r: Role| {
            use Role::*;
            [Button, Toggle, Slider, Spin, Entry, Tab].contains(&r)
        };
        let all = all.filter(|(i, _)| used(t.nodes[*i].role));
        all.map(|(i, h)| (bare(&h.action), format!("{:?}", t.nodes[i].role), h)).collect()
    }
    fn nodes(&self, w: usize) -> Vec<usize> {
        let t = &self.sheet.tree;
        let frames = t.nodes[0].children.clone();
        let of = |i: usize| self.sheet.ways.get(&t.nodes[i].id).map(|s| s.window);
        // A frame has no way of its own, but what is in it does.
        let mut all = vec![];
        for f in frames {
            let mut list = vec![f];
            let mut k = 0;
            while k < list.len() {
                list.extend(&t.nodes[list[k]].children);
                k += 1;
            }
            if list.iter().find_map(|i| of(*i)) == Some(w) {
                all = list;
            }
        }
        all
    }
    /// The holes of window `w`, which shows these texts.
    pub fn holes(&self, w: usize, texts: &[Seen]) -> Vec<Hole> {
        let t = &self.sheet.tree;
        let mut out = vec![];
        let mut say = |kind: String, what: String| out.push(Hole { kind, what });
        let nodes = self.nodes(w);
        // Spots that answer the pointer.
        let met: Vec<_> = self.sheet.met.iter().filter(|m| m.window == w).collect();
        for m in &met {
            if m.node.is_none() {
                let h = m.hit;
                let at = format!("{:.0} {:.0} {:.0}x{:.0}", h.x, h.y, h.w, h.h);
                say(format!("not told: spot {}", bare(&h.action)), at);
            }
        }
        // Texts.
        for s in texts {
            let own = words(&s.text);
            if own.is_empty() {
                continue;
            }
            let p = (s.at.center_x(), s.at.center_y());
            let on = |h: &Hit| p.0 >= h.x && p.0 < h.x + h.w && p.1 >= h.y && p.1 < h.y + h.h;
            let knows = |i: usize, own: &[String]| {
                let mut at = i;
                let mut left: Vec<&String> = own.iter().collect();
                loop {
                    left.retain(|w| !self.told[at].contains(w));
                    if left.is_empty() || at == 0 {
                        return left.is_empty();
                    }
                    at = t.nodes[at].parent;
                }
            };
            let under = met.iter().rev().filter(|m| on(&m.hit)).filter_map(|m| m.node);
            let under: Vec<usize> = under.collect();
            // Half of it still looks out beside a dialog, which is larger for
            // fingers than it is drawn.
            let dialog = |i: &&usize| path(t, **i).contains("dialog \"");
            if s.behind && under.first().filter(dialog).is_some() {
                continue;
            }
            // The first letter of a word of its name stands for it on a button.
            let sign = |i: usize| super::words::stands_for(&s.text, &t.nodes[i].name);
            if under.first().is_some_and(|i| sign(*i)) {
                continue;
            }
            if under.iter().any(|i| knows(*i, &own)) || nodes.iter().any(|i| knows(*i, &own)) {
                continue;
            }
            let place = format!("{:.0} {:.0}", s.at.left, s.at.top);
            match under.first() {
                Some(i) => say(
                    format!("not told: text in a control, {}", short(s.from)),
                    format!("“{}” at {place} in {}", s.text, path(t, *i)),
                ),
                None => say(
                    format!("not told: text, {}", short(s.from)),
                    format!("“{}” at {place}", s.text),
                ),
            }
        }
        // Nodes that say too little, or the same as another one.
        for i in nodes {
            let n = &t.nodes[i];
            let what = path(t, i);
            if n.name.trim().is_empty() {
                say(format!("no name: {:?}", n.role), what.clone());
            }
            let value = matches!(n.role, Role::Slider | Role::Spin);
            if value && n.value.trim().is_empty() {
                say(format!("no value: {:?}", n.role), what.clone());
            }
            let control = value || matches!(n.role, Role::Button | Role::Toggle);
            if control && n.about.is_empty() {
                say(format!("no description: {:?}", n.role), what.clone());
            }
            for (k, c) in n.children.iter().enumerate() {
                let same = |d: &&usize| {
                    let (c, d) = (&t.nodes[*c], &t.nodes[**d]);
                    c.role == d.role && c.name == d.name && c.value == d.value
                };
                let other = n.children[..k].iter().find(same);
                let row = matches!(t.nodes[*c].role, Role::ListItem | Role::TreeItem | Role::Cell);
                // A readout may well show the same twice.
                let row = row || t.nodes[*c].role == Role::Label;
                if other.is_some() && !row {
                    let at = [other, Some(c)].map(|i| i.and_then(|i| t.nodes[*i].area));
                    let what = format!("{} at {at:?}", path(t, *c));
                    say(format!("told twice: {:?}", t.nodes[*c].role), what);
                }
            }
            self.order(i, &mut say);
        }
        out
    }
    /// What comes later is not above or beside what came before.
    fn order(&self, i: usize, say: &mut impl FnMut(String, String)) {
        let t = &self.sheet.tree;
        // A list goes by its own order: a bank of pads begins in its lowest
        // row, and a ring at its top.
        if matches!(t.nodes[i].role, Role::List | Role::Tree | Role::Table) {
            return;
        }
        // What lies over the rest is told after it.
        let over = |i: &usize| t.nodes[*i].role == Role::Dialog;
        let placed = |i: &usize| t.nodes[*i].area.filter(|_| !over(i)).map(|a| (*i, a));
        let kids: Vec<_> = t.nodes[i].children.iter().filter_map(placed).collect();
        for (k, (a, x)) in kids.iter().enumerate() {
            for (b, y) in kids.iter().skip(k + 1) {
                let over = |f: usize| (x[f] + x[f + 2]).min(y[f] + y[f + 2]) - x[f].max(y[f]);
                // In one line, or in one column.
                let line = over(1) * 2 > x[3].min(y[3]);
                let column = over(0) * 2 > x[2].min(y[2]);
                let before = match (line, column) {
                    (true, false) => y[0] < x[0],
                    (false, true) => y[1] < x[1],
                    _ => false,
                };
                if before {
                    let what = format!("{} at {y:?} comes after {} at {x:?}", path(t, *b), path(t, *a));
                    let others = kids.iter().map(|(k, a)| format!("{} {a:?}", t.nodes[*k].name));
                    let what = format!("{what}, of {}", others.collect::<Vec<_>>().join("; "));
                    say(format!("out of order in {:?}", t.nodes[i].role), what);
                    return;
                }
            }
        }
    }
    pub fn focus(&self) -> Option<&Node> {
        let t = &self.sheet.tree;
        let focused = |n: &&Node| n.state.has(State::FOCUSED);
        t.nodes.iter().find(focused)
    }
}
