// SPDX-License-Identifier: GPL-3.0-or-later
//! Puts what was drawn in any order into the order of reading. Where a gap goes
//! through all of it from side to side, what is above comes first, and where one
//! goes through from top to bottom, what is at the left does. What has no such
//! gap is read from the left in a line and from the top in a column.
use super::tree::{Role, Tree};

type Area = [i32; 4];
/// What lies over each other by less than this is beside each other.
const TOUCH: i32 = 3;

/// The smallest area that holds both.
fn join(a: Option<Area>, b: Area) -> Area {
    let Some(a) = a else { return b };
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let low = (a[1] + a[3]).max(b[1] + b[3]);
    [x, y, right - x, low - y]
}
/// Parts of `all` between gaps along one axis, in their order.
fn parts(all: &mut [(Area, usize)], axis: usize) -> Vec<usize> {
    all.sort_by_key(|(a, _)| (a[axis], a[1 - axis]));
    let mut ends = vec![];
    let mut far = i32::MIN;
    for (i, (a, _)) in all.iter().enumerate() {
        if i > 0 && a[axis] + TOUCH > far {
            ends.push(i);
        }
        far = far.max(a[axis] + a[axis + 2]);
    }
    ends.push(all.len());
    ends
}
fn sort(all: &mut [(Area, usize)]) {
    if all.len() < 2 {
        return;
    }
    for axis in [1, 0] {
        let ends = parts(all, axis);
        if ends.len() > 1 {
            let mut from = 0;
            for to in ends {
                sort(&mut all[from..to]);
                from = to;
            }
            return;
        }
    }
    // They reach into each other. Whatever has nothing left before it is next,
    // and of those the highest.
    let n = all.len();
    let first = |i: usize, j: usize| before(all[i].0, all[j].0);
    let mut wait: Vec<usize> = (0..n).map(|j| (0..n).filter(|i| first(*i, j)).count()).collect();
    let mut left: Vec<usize> = (0..n).collect();
    let mut out = vec![];
    while !left.is_empty() {
        let next = |k: &usize| (wait[left[*k]], all[left[*k]].0[1], all[left[*k]].0[0]);
        let k = (0..left.len()).min_by_key(next).unwrap_or(0);
        let i = left.remove(k);
        for j in &left {
            wait[*j] -= usize::from(before(all[i].0, all[*j].0));
        }
        out.push(all[i]);
    }
    all.copy_from_slice(&out);
}
/// Two in one line are read from the left, two in one column from the top.
fn before(a: Area, b: Area) -> bool {
    let shares = |f: usize| {
        let both = (a[f] + a[f + 2]).min(b[f] + b[f + 2]) - a[f].max(b[f]);
        both * 2 > a[f + 2].min(b[f + 2])
    };
    match (shares(1), shares(0)) {
        (true, false) => a[0] < b[0],
        (false, true) => a[1] < b[1],
        _ => false,
    }
}
pub fn order(t: &mut Tree) {
    // What holds others is where those are. Children come after their parents.
    for i in (1..t.nodes.len()).rev() {
        let holds = matches!(
            t.nodes[i].role,
            Role::Panel
                | Role::Dialog
                | Role::List
                | Role::Tree
                | Role::Tabs
                | Role::StatusBar
                | Role::Table
        );
        if holds && t.nodes[i].area.is_none() {
            let kids = t.nodes[i].children.iter();
            let areas = kids.filter_map(|c| t.nodes[*c].area);
            t.nodes[i].area = areas.fold(None, |all, a| Some(join(all, a)));
        }
    }
    for i in 0..t.nodes.len() {
        // A table goes by its rows, with the heads first.
        if t.nodes[i].grid.is_some() {
            let mut kids = std::mem::take(&mut t.nodes[i].children);
            kids.sort_by_key(|c| t.nodes[*c].cell);
            t.nodes[i].children = kids;
            continue;
        }
        // Lists that are made from the song are in its order.
        if i == 0 || t.nodes[i].total > 0 || t.nodes[i].children.len() < 2 {
            continue;
        }
        let kids = std::mem::take(&mut t.nodes[i].children);
        // What lies over the others comes after them. What is nowhere stays
        // behind the one that it was put behind.
        let mut groups: [Vec<(Area, usize)>; 2] = Default::default();
        let mut after: Vec<Vec<usize>> = vec![];
        let mut first = vec![];
        for c in kids {
            let over = t.nodes[c].role == Role::Dialog;
            match (t.nodes[c].area, after.last_mut()) {
                (Some(a), _) => {
                    groups[usize::from(over)].push((a, after.len()));
                    after.push(vec![c]);
                }
                (None, Some(last)) => last.push(c),
                (None, None) => first.push(c),
            }
        }
        for g in &mut groups {
            sort(g);
            for (_, k) in g {
                first.append(&mut after[*k]);
            }
        }
        t.nodes[i].children = first;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::access::tree::{mark, Node};

    fn read(all: &[(&str, Area)]) -> String {
        let mut t = Tree::new("Test");
        let p = t.add(0, Node::new(1, Role::Panel, "All"));
        for (name, area) in all {
            let mut n = Node::new(mark(name), Role::Button, name.to_string());
            n.area = (area[2] > 0).then_some(*area);
            t.add(p, n);
        }
        order(&mut t);
        let names = t.nodes[p].children.iter().map(|c| t.nodes[*c].name.clone());
        names.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn what_is_drawn_in_any_order_is_read_by_lines_and_columns() {
        let all = [
            ("d", [60, 30, 20, 20]),
            ("b", [30, 2, 20, 20]),
            ("nowhere", [0, 0, 0, 0]),
            ("a", [0, 0, 20, 24]),
            ("c", [0, 30, 20, 20]),
        ];
        assert_eq!(read(&all), "a b nowhere c d");
        // Two columns that share no line are read one after the other.
        let all = [
            ("right", [100, 0, 50, 90]),
            ("low", [0, 50, 50, 40]),
            ("high", [0, 0, 50, 40]),
        ];
        assert_eq!(read(&all), "high low right");
        assert_eq!(read(&[("b", [5, 9, 9, 9]), ("a", [0, 0, 9, 10])]), "a b");
    }
}
