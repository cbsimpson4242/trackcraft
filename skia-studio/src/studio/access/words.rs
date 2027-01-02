// SPDX-License-Identifier: GPL-3.0-or-later
//! Texts that were drawn and that nothing in the tree tells of: readouts, heads
//! of tables, footers, and what an empty page says. Each becomes a text of the
//! group that it stands in. What is written on a control belongs to what the
//! control says about itself, and the numbers in a picture become one text.
//! So a page that somebody adds is told, even before they thought of it.
use super::{
    model::Sheet,
    names::room,
    tree::{Node, Role},
    *,
};
use tree::Tree;
use crate::paint::words::Word;
use std::collections::BTreeMap;

/// The height of the status line.
const FOOT: f32 = crate::workspace::FOOT;
/// How far from a number the thing may be that tells of it, in pixels.
const NEAR: i32 = 90;
/// The most that an edge between two parts of a window is wide.
const EDGE: f32 = 10.;

/// The words of a text as they are said, without their case.
fn parts(text: &str) -> Vec<String> {
    let text = say::line(&say::value(&text.replace('−', "-")));
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '%' | '#' | '\'');
    let words = text.split(|c| !inside(c));
    let words = words.map(|w| w.trim_matches(['.', '\'']).trim_end_matches('-').to_lowercase());
    words.filter(|w| !w.is_empty()).collect()
}
/// A button has no room for more than the first letters of what it does.
pub(super) fn stands_for(sign: &str, name: &str) -> bool {
    let sign = sign.trim().to_lowercase();
    let short = sign.chars().count() <= 3 && sign.chars().all(char::is_alphabetic);
    short && name.split_whitespace().any(|w| w.to_lowercase().starts_with(&sign))
}
fn holds(r: Role) -> bool {
    use Role as R;
    matches!(r, R::Panel | R::Dialog | R::List | R::Tree | R::Tabs | R::StatusBar | R::Frame | R::Table)
}
/// What is written over the picture of a list belongs to the list.
fn listed(r: Role) -> bool {
    matches!(r, Role::List | Role::Tree | Role::Table)
}
fn on_it(h: &Hit, x: f32, y: f32) -> bool {
    x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h
}
fn gap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let side = |f: usize| (a[f] - b[f] - b[f + 2]).max(b[f] - a[f] - a[f + 2]).max(0.);
    side(0) + 2. * side(1)
}

/// The words that the nodes of a window say, and where.
struct Known {
    at: HashMap<String, Vec<usize>>,
    from: usize,
}
impl Known {
    fn of(nodes: &[Node], from: usize) -> Self {
        let mut at: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, n) in nodes.iter().enumerate().skip(from) {
            let text = n.text.as_ref().map_or("", |t| t.text.as_str());
            for word in [&n.name, &n.value, &n.about, text].into_iter().flat_map(parts) {
                let all = at.entry(word).or_default();
                if all.last() != Some(&i) {
                    all.push(i);
                }
            }
        }
        Self { at, from }
    }
    fn says(&self, i: usize, word: &String) -> bool {
        self.at.get(word).is_some_and(|all| all.binary_search(&i).is_ok())
    }
    /// A thing and what it is in say all of it between them.
    fn told_by(&self, t: &Tree, mut i: usize, own: &[String]) -> bool {
        let mut left: Vec<&String> = own.iter().collect();
        while i >= self.from && !left.is_empty() {
            left.retain(|w| !self.says(i, w));
            i = t.nodes[i].parent;
        }
        left.is_empty()
    }
    /// Things that say all of it by themselves.
    fn all(&self, own: &[String]) -> Vec<usize> {
        let lists: Option<Vec<&Vec<usize>>> = own.iter().map(|w| self.at.get(w)).collect();
        let Some(mut lists) = lists else { return vec![] };
        lists.sort_by_key(|l| l.len());
        let Some((first, rest)) = lists.split_first() else {
            return vec![];
        };
        let all = |i: &&usize| rest.iter().all(|l| l.binary_search(i).is_ok());
        first.iter().filter(all).copied().collect()
    }
}

impl Studio {
    /// The rest of what can be read in a window, whose nodes begin at `from`.
    pub(super) fn tell_words(&self, s: &mut Sheet, w: usize, from: usize) {
        let words = self.shown_words(w);
        if words.is_empty() {
            return;
        }
        let known = Known::of(&s.tree.nodes, from);
        let high = self.shown_high(w);
        let first = s.met.iter().position(|m| m.window == w).unwrap_or(s.met.len());
        let mut on: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut pictures: BTreeMap<usize, (Vec<String>, [f32; 4])> = BTreeMap::new();
        let mut free: Vec<(usize, Word)> = vec![];
        for word in words {
            let own = parts(&word.text);
            if own.is_empty() {
                continue;
            }
            let [x, y, wide, tall] = word.area;
            let (cx, cy) = (x + wide / 2., y + tall / 2.);
            if cy > high - FOOT && !s.met[first..].iter().any(|m| on_it(&m.hit, cx, cy)) {
                let bar = s.rooms(&[room("status", Role::StatusBar, "Status")]);
                if !known.told_by(&s.tree, bar, &own) && known.all(&own).is_empty() {
                    free.push((bar, word));
                }
                continue;
            }
            let under = (first..s.met.len()).rev().find(|k| on_it(&s.met[*k].hit, cx, cy));
            let host = under.and_then(|k| s.met[k].node);
            if let Some(i) = host {
                let name = &s.tree.nodes[i].name;
                if known.told_by(&s.tree, i, &own) || stands_for(&word.text, name) {
                    continue;
                }
            }
            // Numbers are everywhere. One that says something stands beside what
            // it is about.
            let clear = own.iter().any(|w| w.chars().filter(|c| c.is_alphabetic()).count() > 3);
            let at = s.area_of(word.area);
            let close = |i: &usize| {
                let n = &s.tree.nodes[*i];
                n.area.is_none_or(|a| gap(a.map(|v| v as f32), at.map(|v| v as f32)) <= NEAR as f32)
            };
            let all = known.all(&own);
            if all.iter().any(|i| clear || close(i)) {
                continue;
            }
            match host {
                Some(i) if !holds(s.tree.nodes[i].role) || listed(s.tree.nodes[i].role) => {
                    let all = on.entry(i).or_default();
                    if !all.contains(&word.text) {
                        all.push(word.text);
                    }
                }
                Some(i) => free.push((i, word)),
                None => match under {
                    // A field that only holds other things, or a picture.
                    Some(k) => {
                        let h = s.met[k].hit;
                        let p = pictures.entry(k).or_insert((vec![], [h.x, h.y, h.w, h.h]));
                        if !p.0.contains(&word.text) {
                            p.0.push(word.text);
                        }
                    }
                    None => free.push((self.nearest(s, first, word.area), word)),
                },
            }
        }
        for (i, all) in on {
            let n = &mut s.tree.nodes[i];
            let text = say::list(all.iter().map(|t| say::value(t)).collect::<Vec<_>>().iter().map(String::as_str));
            n.about = match n.about.is_empty() {
                true => told!("Shows {text}", text),
                false => format!("{} {}", n.about.trim_end(), told!("Shows {text}", text)),
            };
        }
        for (k, (all, area)) in pictures {
            let at = self.nearest(s, first, area);
            let text: Vec<String> = all.iter().map(|t| say::line(&say::value(t))).collect();
            let text = say::list(text.iter().map(String::as_str));
            s.written(at, &format!("picture {k}"), &text, area);
        }
        for (at, w) in free {
            let text = say::line(&say::value(&w.text));
            let key = format!("word {:.0} {:.0}", w.area[0], w.area[1]);
            s.written(at, &key, &text, w.area);
        }
    }
    /// The group that something without a place of its own stands in: that of
    /// the control beside it.
    fn nearest(&self, s: &Sheet, first: usize, area: [f32; 4]) -> usize {
        // An edge that is dragged lies between two groups and says nothing about
        // whose text is beside it.
        let edge = |h: &Hit| h.w.min(h.h) <= EDGE && h.w.max(h.h) >= 10. * EDGE;
        let all = s.met[first..].iter().filter(|m| !edge(&m.hit));
        let all = all.filter_map(|m| Some((m, m.node?)));
        let best = all.min_by(|(a, _), (b, _)| {
            let far = |h: &Hit| gap([h.x, h.y, h.w, h.h], area);
            far(&a.hit).total_cmp(&far(&b.hit))
        });
        let Some((_, mut i)) = best else { return s.frame };
        while !holds(s.tree.nodes[i].role) && i != 0 {
            i = s.tree.nodes[i].parent;
        }
        match i {
            0 => s.frame,
            i => i,
        }
    }
}
