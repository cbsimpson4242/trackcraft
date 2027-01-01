// SPDX-License-Identifier: GPL-3.0-or-later
//! The list for whoever listens. Nobody has listened to these sounds while they
//! were made. What is measured says that a sound keeps to its aim, and not that
//! it is a good one.
use super::*;

const LIST: &str = include_str!("../ears.md");
/// What says that it is like a voice or like something that is played by hand.
/// No measure here can tell whether it is, so these come earlier in the list.
const LIKENESS: [&str; 5] = ["Choir", "Strings", "Brass", "Reed", "Keys"];
const UNSURE: f64 = 0.3;

/// Writes the list to the file that `EARS` names.
#[test]
#[ignore = "writes the list for whoever listens"]
fn write_the_list_for_ears() {
    let Some(path) = std::env::var_os("EARS") else {
        return;
    };
    let mut rows = vec![];
    for sorts in [&INSTRUMENTS[..], &OTHERS[..]] {
        let all: Vec<_> = sorts.iter().map(|s| heard(s)).collect();
        let all: Vec<_> = all.iter().flat_map(|x| x.iter()).collect();
        let found = each(all.len(), |i| {
            let (s, h) = all[i];
            let h = h.as_ref().unwrap();
            let others = all.iter().filter(|x| !std::ptr::eq(x.0, *s));
            let far = others.map(|x| {
                let other = x.1.as_ref().unwrap();
                (between((s, h), (x.0, other)), x.0.name)
            });
            let far = far.min_by(|a, b| a.0.total_cmp(&b.0));
            let far = far
                .filter(|x| x.0 < 1e9)
                .map(|x| (x.0 / h.mark.least(), x.1));
            let alike = far.map_or(1., |x| x.0 - 1.);
            let doubt = if LIKENESS.contains(&s.category) {
                UNSURE
            } else {
                0.
            };
            let sure = h.sheet.near.min(alike) - doubt;
            let mut why = match far {
                Some((x, name)) if alike < h.sheet.near => format!("next to {name} ({x:.1})"),
                _ if h.sheet.closest.is_empty() => "nothing is close to a limit".into(),
                _ => format!("close to its limit: {}", h.sheet.closest),
            };
            if doubt > 0. {
                why += ", and no measure tells whether it is like its name";
            }
            (sure, line(s, &h.text, &why))
        });
        rows.extend(found);
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut text = String::from(HEAD);
    for (_, line) in rows {
        writeln!(text, "{line}").unwrap();
    }
    std::fs::write(path, text).unwrap();
}
fn line(s: &Sound, found: &str, why: &str) -> String {
    format!(
        "- **{}** ({}): {}. {found}; {why}.",
        s.name,
        place(s),
        s.about
    )
}
fn place(s: &Sound) -> String {
    match s.sort {
        Sort::Instrument(kind) => format!("{}, {}", kind.name(), s.category),
        Sort::Patch(Role::Instrument) => format!("Patch, {}", s.category),
        Sort::Patch(Role::Effect) => "Patch among the effects".into(),
        Sort::Patch(Role::Notes) => "Patch among the note effects".into(),
        Sort::Kit => "Kit".into(),
        Sort::Effect(kind) => kind.name().into(),
        Sort::Row => "Chain of devices".into(),
        Sort::Notes => "Chain of note effects".into(),
        Sort::Modulator(kind) => format!("Modulator, {}", kind.name()),
    }
}
const HEAD: &str = "\
# A list for ears

Nobody has listened to any of these sounds yet. Each one was made to a written
aim, and its settings were found by measuring what it gives. That holds its
loudness, its pitch, its times and its weight, and that two of a kind are not the
same. It does not tell whether a sound is a good one.

One line for each sound: what it is meant to be, what was measured, and what is
least certain about it. Those that come closest to a limit, those that are most
like another one, and those that are named after something that is blown, bowed,
sung or struck stand first. The number behind \"next to\" is the distance, where 1
is the least that is allowed. \"Touched\" is what the wheel, pressure and the slide
of a finger change, in dB, and a word in brackets is a control and what a quarter
turn of it changes. `write_the_list_for_ears` in
`desktop/src/session/library/supplied/tests/ears.rs` writes this file again.

";

/// Whoever adds, renames or describes a sound writes the list again.
#[test]
fn the_list_for_ears_has_every_sound_once() {
    let mut here: BTreeMap<String, usize> = BTreeMap::new();
    for l in LIST.lines().filter(|l| l.starts_with("- **")) {
        let name = l.split(": ").take(2).collect::<Vec<_>>().join(": ");
        *here.entry(name).or_default() += 1;
    }
    for s in all() {
        let want = line(s, "", "");
        let want = want.split(". ;").next().unwrap();
        let found = LIST.lines().filter(|l| l.starts_with(want)).count();
        assert_eq!(found, 1, "{want}");
    }
    assert_eq!(here.values().sum::<usize>(), all().len());
}

/// How many there were and how many there are, for the description of a change.
#[test]
#[ignore = "prints a table for people"]
fn print_the_table() {
    let mut of: BTreeMap<(String, String), [usize; 2]> = BTreeMap::new();
    for item in factory::all() {
        let Origin::Factory(thing) = item.origin else {
            continue;
        };
        if thing.plain() {
            continue;
        }
        let new = is_new(thing);
        let role = |r: Role| format!("Patch as {r:?}");
        let sort = match thing {
            factory::Thing::Sound(i) => match all()[i].sort {
                Sort::Patch(r) => role(r),
                _ => sort_of(thing),
            },
            _ => sort_of(thing),
        };
        for category in [item.about.category.clone(), "all".into()] {
            let n = of.entry((sort.clone(), category)).or_default();
            n[0] += usize::from(!new);
            n[1] += 1;
        }
    }
    for ((sort, category), [old, now]) in of {
        println!("TABLE {sort} | {category} | {old} | {now}");
    }
}
