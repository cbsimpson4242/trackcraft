// SPDX-License-Identifier: GPL-3.0-or-later
use super::{
    super::{commands, keymap, shell_tests::*, Studio},
    *,
};
use anyhow::Result;
use std::collections::BTreeSet;

/// Every source that writes on the screen.
fn drawn() -> String {
    fn read(dir: &std::path::Path, out: &mut String) {
        for f in std::fs::read_dir(dir).unwrap() {
            let f = f.unwrap().path();
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if f.is_dir() {
                read(&f, out);
            } else if name.ends_with(".rs") && !name.contains("tests") && name != "whereis.rs" {
                out.push_str(&std::fs::read_to_string(&f).unwrap());
            }
        }
    }
    let mut all = String::new();
    read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
    all
}

#[test]
fn every_command_has_a_control_or_a_reason() {
    let all = &registry().list;
    let mut bad = vec![];
    for (i, c) in all.iter().enumerate() {
        match of(i) {
            // Whoever adds a command without a key says where it is.
            No("Nothing on the screen does it yet") => bad.push(format!("{}: not told", c.id)),
            No("Its control is gone") => bad.push(format!("{}: names a control that is gone", c.id)),
            Page(k, true) if !k.lowers() => bad.push(format!("{}: {} does not lower", c.id, k.label)),
            _ => {}
        }
        let text = told(i);
        if text.contains("..") || text.ends_with('.') {
            bad.push(format!("{}: {text}", c.id));
        }
    }
    // Without a key a line about all keys of a place says too little, unless
    // the place is a page of its own.
    let general = |i: usize| {
        let c = &all[i];
        let own = matches!(c.context, Context::Sheet(_));
        let rest = read(&rest(c.context), false);
        !own && of(i) == rest
    };
    let vague = (0..all.len()).filter(|i| all[*i].defaults.is_empty() && general(*i));
    bad.extend(vague.map(|i| format!("{}: has no key and no line of its own", all[i].id)));
    assert!(bad.is_empty(), "{}\n{} in all", bad.join("\n"), bad.len());
}

#[test]
fn what_the_lines_name_is_there() {
    let drawn = drawn();
    let ids: Vec<&str> = registry().list.iter().map(|c| &*c.id).collect();
    let mut bad = vec![];
    let mut taken = BTreeSet::new();
    for (name, is) in LINES {
        let fits: Vec<&&str> = match name.strip_suffix('*') {
            Some(start) => ids.iter().filter(|i| i.starts_with(start)).collect(),
            None => ids.iter().filter(|i| *i == name).collect(),
        };
        // A line that no command is left for is an old one, or a slip.
        if !fits.iter().any(|i| taken.insert(**i)) {
            bad.push(format!("{name}: no command needs this line"));
        }
        let (Text(text) | Nothing(text)) = is else { continue };
        for quoted in text.split('“').skip(1) {
            let quoted = quoted.split('”').next().unwrap();
            if !drawn.contains(&format!("\"{quoted}\"")) {
                bad.push(format!("{name}: “{quoted}” is nowhere on the screen"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What a page shows cannot be in a line that says there is nothing.
#[test]
fn no_page_shows_what_is_said_to_have_no_control() -> Result<()> {
    let mut bad = std::collections::BTreeMap::new();
    let mut found = 0;
    for (name, mut a) in super::super::touch::sizes::pages()? {
        look(&mut a, SIZES[0]);
        for i in a.hits.iter().filter_map(|h| commands::action_of(h.action)) {
            found += 1;
            if let No(why) = of(i) {
                let id = registry().list[i].id.as_ref();
                bad.entry(id).or_insert(format!("{id}: is on {name}, but “{why}”"));
            }
        }
    }
    assert!(found > 1000, "{found}");
    let bad: Vec<_> = bad.into_values().collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    Ok(())
}
fn words(a: &mut Studio) -> Vec<String> {
    crate::paint::audit::begin();
    see(a);
    let seen = crate::paint::audit::end();
    seen.into_iter().map(|t| t.0).collect()
}
#[test]
fn the_shortcuts_page_says_it() -> Result<()> {
    let mut a = wide(2)?;
    key(&mut a, "Ctrl+F8")?;
    a.type_text("solo safe track")?;
    let said = words(&mut a);
    let want = "On the screen: Right-click S on the track";
    assert!(said.iter().any(|t| t == want), "{said:?}");
    // With a key it says what the command does.
    let said = {
        let solo = commands::index("track.solo-safe");
        let chord = keymap::Chord::parse("F13").unwrap();
        a.desk.map.bind(solo, chord, false, keymap::Clash::Ask)?;
        words(&mut a)
    };
    assert!(!said.iter().any(|t| t == want));
    Ok(())
}
