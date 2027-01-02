// SPDX-License-Identifier: GPL-3.0-or-later
//! Every choice of every page. All that can be pressed is pressed, and where a
//! list opens it has to be one that changes nothing until something is taken,
//! marks what the control is, and sets the same as a step.
use super::{
    sharp::{made, SHOWN},
    *,
};
use choices::Row;
use std::collections::{BTreeMap, BTreeSet};

/// Choices that a press steps through all the same, and why.
const STEPS: [(&str, &str); 0] = [];

/// What the page says and how far the project is.
fn state(a: &Studio) -> (u64, usize, Vec<String>) {
    let say = |t: &crate::bridge::Tool| format!("{} {} {}", t.group, t.label, t.value);
    (a.now.id, a.undo.len(), a.panel.tools.iter().map(say).collect())
}
/// What can be pressed in the first window, once each.
fn spots(a: &mut Studio) -> Vec<(Action, (f32, f32))> {
    let hits = a.window_hits(0);
    let mut out: Vec<(Action, (f32, f32))> = vec![];
    for h in &hits {
        let (x, y) = middle(*h);
        let over = hits.iter().rev().find(|o| {
            (o.x..o.x + o.w).contains(&x) && (o.y..o.y + o.h).contains(&y)
        });
        let own = over.is_some_and(|o| o.action == h.action);
        if own && out.iter().all(|o| o.0 != h.action) {
            out.push((h.action, (x, y)));
        }
    }
    out
}
fn touch(a: &mut Studio, (x, y): (f32, f32)) -> Result<()> {
    a.window_enter(a.window_ids()[0]);
    a.window_press(x, y)?;
    a.window_release()
}
fn take(a: &mut Studio, row: &Row) -> Result<()> {
    let c = a.desk.choices.as_mut().context("No list")?;
    let at = c.rows.iter().position(|r| r == row).context("No such row")?;
    c.at = c.found.iter().position(|i| *i == at).context("Not found")?;
    press(a, 0, "Enter")
}
fn marked(a: &Studio) -> Option<Row> {
    let c = a.desk.choices.as_ref()?;
    Some(c.rows[c.now?].clone())
}
/// Things that are about the program and the machine, and no choices.
fn apart(a: Action) -> bool {
    matches!(
        a,
        Play | Stop
            | Record
            | Save
            | Export
            | Action::Window(_)
            | Action::Help(_)
            | Action::Library(_)
            | Action::Resize
    )
}
/// A number, on or off, and a button are no choices.
fn plain(value: &str) -> bool {
    let v = value.trim_start_matches(['-', '+', '.', ' ', '−']);
    v.is_empty() || v.starts_with(|c: char| c.is_ascii_digit()) || ["On", "Off"].contains(&v)
}

#[derive(Default)]
struct Found {
    lists: BTreeMap<String, usize>,
    steps: BTreeSet<String>,
    wrong: Vec<String>,
}
fn label(a: &Studio, action: Action) -> String {
    match action {
        Tool(k) => {
            let t = a.panel.tools.get(k);
            t.map_or("?".into(), |t| format!("{} / {}", t.group, t.label))
        }
        Action::Inspect(inspector::Part::Row(i)) => {
            let r = a.inspector.rows.get(i);
            r.map_or("?".into(), |r| format!("Inspector {} / {}", r.section, r.label))
        }
        a => format!("{a:?}").split(['(', ' ']).take(3).collect::<Vec<_>>().join(" "),
    }
}
fn walk(what: &str, open: &dyn Fn() -> Result<Studio>, found: &mut Found) -> Result<()> {
    let mut a = open()?;
    seen(&mut a);
    let list = spots(&mut a);
    let same = |a: &mut Studio| spots(a).iter().map(|s| s.0).eq(list.iter().map(|s| s.0));
    for (action, at) in &list {
        if apart(*action) {
            continue;
        }
        let name = label(&a, *action);
        let before = state(&a);
        let _ = touch(&mut a, *at);
        let mut fresh = false;
        if a.desk.choices.is_some() {
            *found.lists.entry(format!("{name}")).or_default() += 1;
            seen(&mut a);
            if state(&a) != before {
                found.wrong.push(format!("{what}, {name}: asking has changed something"));
            }
            let own = marked(&a);
            press(&mut a, 0, "Escape")?;
            if a.desk.choices.is_some() || state(&a) != before {
                found.wrong.push(format!("{what}, {name}: Escape does not put it back"));
            }
            if let (Tool(k), Some(own)) = (*action, own) {
                if let Err(e) = compared(&mut a, k, *at, &own) {
                    found.wrong.push(format!("{what}, {name}: {e:#}"));
                }
                fresh = true;
            }
        } else {
            a.windows_settle();
            seen(&mut a);
            if let Tool(k) = *action {
                let now = state(&a).2;
                let value = |i: usize| a.panel.tools.get(i).map(|t| t.value.clone());
                let was = before.2.get(k).cloned().unwrap_or_default();
                let now = now.get(k).cloned().unwrap_or_default();
                let words = value(k).is_some_and(|v| !plain(&v));
                let was_words = !plain(was.trim_start_matches(name.replace(" / ", " ").as_str()).trim());
                let kept = now.starts_with(&name.replace(" / ", " "));
                if was != now && kept && words && was_words {
                    found.steps.insert(format!("{name}: {was} > {now}"));
                }
            }
            fresh |= state(&a) != before;
        }
        if fresh || a.overlay() || !same(&mut a) {
            a = open()?;
            seen(&mut a);
        }
    }
    Ok(())
}
/// A step from what the control is, and the same taken from the list.
fn compared(a: &mut Studio, k: usize, at: (f32, f32), own: &Row) -> Result<()> {
    let (start, first) = (bytes(a), state(a));
    if a.adjust(k, 1).is_err() {
        return Ok(());
    }
    a.windows_settle();
    seen(a);
    let stepped = (bytes(a), state(a));
    touch(a, at)?;
    let Some(next) = marked(a) else {
        return Ok(());
    };
    press(a, 0, "Escape")?;
    match stepped.1 .1 > first.1 {
        true => a.action(Undo)?,
        false if next != *own => {
            touch(a, at)?;
            take(a, own).context("going back")?;
        }
        false => return Ok(()),
    }
    a.windows_settle();
    seen(a);
    ensure!(bytes(a) == start, "going back leaves another project");
    touch(a, at)?;
    ensure!(a.desk.choices.is_some(), "no list the second time: {}", a.status);
    take(a, &next).with_context(|| format!("taking {}", next.name))?;
    a.windows_settle();
    seen(a);
    let taken = (bytes(a), state(a));
    ensure!(taken.0 == stepped.0, "{} is another edit than a step", next.name);
    ensure!(taken.1 .2 == stepped.1 .2, "{} shows something else than a step", next.name);
    let grown = (taken.1 .1 as i64 - first.1 as i64, stepped.1 .1 as i64 - first.1 as i64);
    ensure!(grown.0 == grown.1 && grown.0 <= 1, "{grown:?} steps to undo");
    Ok(())
}

/// Pages that a `go.` command opens, and all that `SHOWN` has.
#[test]
fn a_press_on_a_choice_opens_its_list_and_nothing_else() -> Result<()> {
    let mut found = Found::default();
    let only = std::env::var("PAGE").ok();
    let wanted = |n: &str| only.as_ref().is_none_or(|o| n.contains(o.as_str()));
    let made = || made("", crate::theme::Theme::Dark);
    for (name, open) in SHOWN.iter().filter(|s| wanted(s.0)) {
        let open = || {
            let mut a = made()?;
            open(&mut a)?;
            a.windows_settle();
            Ok(a)
        };
        walk(name, &open, &mut found).with_context(|| name.to_string())?;
    }
    let list = &commands::registry().list;
    for id in list.iter().map(|c| &*c.id).filter(|id| id.starts_with("go.") && wanted(id)) {
        let open = || {
            let mut a = made()?;
            (a.now.track, a.now.clip) = (0, 0);
            let _ = run(&mut a, id);
            Ok(a)
        };
        walk(id, &open, &mut found).with_context(|| id.to_string())?;
    }
    for (l, n) in &found.lists {
        println!("list {n}x {l}");
    }
    let known = |s: &&String| !STEPS.iter().any(|k| s.starts_with(k.0));
    let left: Vec<_> = found.steps.iter().filter(known).collect();
    for l in &left {
        println!("left {l}");
    }
    for w in &found.wrong {
        println!("wrong {w}");
    }
    assert!(left.is_empty() && found.wrong.is_empty());
    Ok(())
}
