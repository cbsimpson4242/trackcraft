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

/// A picture of each window. What a page does beside the program may fail for
/// what is in this project, and says so.
fn seen(a: &mut Studio) {
    let _ = a.tick();
    for id in a.window_ids() {
        draw(a, id, SIZES[0]);
    }
}

/// What a press steps all the same, and why.
const STEPS: [(&str, &str); 27] = [
    ("Grid Comp Mark", "a button, which adds a mark"),
    ("Command snap.coarser", ARROW),
    ("Command snap.finer", ARROW),
    ("Step", ARROW),
    ("Command keys.bank-", ARROW),
    ("Command stretch.formants.lower", ARROW),
    ("Command stretch.tail.lower", ARROW),
    ("Command stretch.gaps.lower", ARROW),
    ("Command stretch.usual.lower", ARROW),
    ("Overlay Row", "a command of the palette that says that it goes to the next"),
    ("Folder / Empty", "a button, which asks whether that is meant"),
    ("Edit knob / Touch", "a button: the next control that is clicked is bound"),
    ("Folder / Open folder", "a button, with what is in there"),
    ("Instrument / Chain", "a button that adds what is missing"),
    ("Instrument / Instrument", "a button that makes a sampler of the notes"),
    ("Slots / Save device", "a button, with what the slot holds"),
    ("Tempo / Lane", "a switch: the lane is there or not"),
    ("Together / Zones", "a button: all of them, or one again"),
    ("Instrument / First key", KEY),
    ("Keys it takes / Lowest key", KEY),
    ("Level / Classic key", KEY),
    ("Playing notes / Lowest key", KEY),
    ("Playing notes / Octave", KEY),
    ("Sequence / Octaves", KEY),
    ("This row / Key", KEY),
    ("To keys / First key", KEY),
    ("Detail / Key", KEY),
];
const ARROW: &str = "an arrow beside the value, which has the list";
const KEY: &str = "a number, though keys are written with letters";

/// What the page says and how far the project is.
fn state(a: &Studio) -> (u64, usize, Vec<String>) {
    let say = |t: &crate::bridge::Tool| format!("{} {} {}", t.group, t.label, t.value);
    (a.now.id, a.undo.len(), a.panel.tools.iter().map(say).collect())
}
/// How far the project is, and what the control is. Other controls may count
/// files or ask a device meanwhile.
fn own_state(a: &Studio, action: Action) -> (u64, usize, Option<String>) {
    let own = match action {
        Tool(k) => a.panel.tools.get(k).map(|t| format!("{} {}", t.label, t.value)),
        _ => None,
    };
    (a.now.id, a.undo.len(), own)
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
    /// What was pressed on another page already, with what it was there.
    done: BTreeSet<String>,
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
        Action::Command(i) => format!("Command {}", commands::registry().list[i as usize].id),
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
        let now = match *action {
            Tool(k) => a.panel.tools.get(k).map(|t| t.value.clone()),
            Action::Inspect(inspector::Part::Row(i)) => {
                a.inspector.rows.get(i).map(|r| r.value.clone())
            }
            a => Some(format!("{a:?}")),
        };
        if !found.done.insert(format!("{name} {now:?}")) {
            continue;
        }
        let (before, held) = (state(&a), own_state(&a, *action));
        choices::stepped();
        let _ = touch(&mut a, *at);
        let passed = choices::stepped();
        let mut fresh = false;
        // The notes of the inspector say beforehand which rows have a list.
        if let Action::Inspect(inspector::Part::Row(i)) = *action {
            let said = a.inspector.rows.get(i).is_some_and(|r| a.listed(r.field));
            // The press may have been for a finder that was open beside it.
            let asked = a.desk.choices.is_some();
            let went = state(&a).0 != before.0;
            if asked && !said || !asked && said && went {
                found.wrong.push(format!("{what}, {name}: its note says something else"));
            }
        }
        if a.desk.choices.is_some() {
            *found.lists.entry(name.clone()).or_default() += 1;
            seen(&mut a);
            if own_state(&a, *action) != held {
                found.wrong.push(format!("{what}, {name}: asking has changed something"));
            }
            let own = marked(&a);
            press(&mut a, 0, "Esc")?;
            if a.desk.choices.is_some() || own_state(&a, *action) != held {
                found.wrong.push(format!("{what}, {name}: Esc does not put it back"));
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
            if passed {
                found.steps.insert(format!("{name}: stepped through a choice, {}", a.status));
            }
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
    let what = a.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
    if a.adjust(k, 1).is_err() {
        return Ok(());
    }
    a.windows_settle();
    seen(a);
    let stepped = (bytes(a), state(a));
    // With more or fewer controls on the page it may have another place now.
    let same = |a: &Studio| a.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
    if same(a) != what {
        return Ok(());
    }
    // Others may have come or gone above it.
    let place = |a: &mut Studio| {
        let all = spots(a);
        let here = all.iter().find(|s| s.0 == Tool(k as _));
        here.map_or(at, |s| s.1)
    };
    let there = place(a);
    touch(a, there)?;
    let Some(next) = marked(a) else {
        return Ok(());
    };
    press(a, 0, "Esc")?;
    match stepped.1 .1 > first.1 {
        true => a.action(Undo)?,
        false if next != *own => {
            touch(a, there)?;
            // A port that is in use alone is offered no more.
            let c = a.desk.choices.as_ref().context("No list")?;
            if !c.rows.contains(own) {
                return Ok(());
            }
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

/// Into how many tests the pages are dealt out.
const PARTS: usize = 6;
/// Pages that a `go.` command opens, and all that `SHOWN` has: every sixth.
fn part(nth: usize) -> Result<()> {
    let mut found = Found::default();
    // To look at some pages alone: `PAGE=text`.
    let only = std::env::var("PAGE").ok();
    let wanted = |n: &str| only.as_ref().is_none_or(|o| n.contains(o.as_str()));
    let made = || made("", crate::theme::Theme::Dark);
    let ids = commands::registry().list.iter().map(|c| &*c.id);
    let pages: Vec<&str> = ids.filter(|id| id.starts_with("go.")).collect();
    let all = SHOWN.iter().map(|s| (s.0, Some(s.1))).chain(pages.into_iter().map(|id| (id, None)));
    for (name, way) in all.skip(nth).step_by(PARTS).filter(|p| wanted(p.0)) {
        let open = || {
            let mut a = made()?;
            match way {
                Some(way) => way(&mut a)?,
                None => {
                    (a.now.track, a.now.clip) = (0, 0);
                    let _ = run(&mut a, name);
                }
            }
            a.windows_settle();
            Ok(a)
        };
        let took = crate::audio::pace::Watch::start();
        walk(name, &open, &mut found).with_context(|| name.to_string())?;
        println!("page {name}: {:.1} s", took.elapsed().as_secs_f64());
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
    assert!(left.is_empty() && found.wrong.is_empty(), "{left:?} {:?}", found.wrong);
    Ok(())
}
macro_rules! parts {
    ($($name:ident $n:literal)*) => {$(
        #[test]
        fn $name() -> Result<()> {
            part($n)
        }
    )*};
}
parts! {
    a_press_on_a_choice_opens_its_list_first 0
    a_press_on_a_choice_opens_its_list_second 1
    a_press_on_a_choice_opens_its_list_third 2
    a_press_on_a_choice_opens_its_list_fourth 3
    a_press_on_a_choice_opens_its_list_fifth 4
    a_press_on_a_choice_opens_its_list_sixth 5
}
