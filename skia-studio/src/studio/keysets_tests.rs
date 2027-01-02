// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{
    commands::{index, registry},
    control::net::host::allowed,
    keymap::{
        over_modulators, refuse,
        sets::{Set, LONGEST, MOST_SETS, PROGRAM},
        Bound, Chord, Clash, Keymap,
    },
    shell_tests::*,
};
use super::*;
use crate::bridge::Spot;
use std::path::Path;

fn chord(k: &str) -> Chord {
    Chord::parse(k).unwrap()
}
fn at(dir: &Path) -> Keymap {
    Keymap::load(dir.join("keys.json")).0
}
fn head() -> String {
    "TrackCraft shortcuts 1\nProgram: 0.1\nName: Test\n".into()
}
/// Every rule that a key has to keep, over all keys in force.
fn lawful(m: &Keymap) {
    let list = &registry().list;
    let mut seen = std::collections::HashSet::new();
    for (i, c) in list.iter().enumerate() {
        for k in m.keys(i) {
            assert!(seen.insert((c.context, *k)), "{k} twice in {:?}", c.context);
            assert!(refuse(c, *k).is_none(), "{k} for {}", c.id);
        }
    }
    for (context, k) in &seen {
        let below = over_modulators(*context) && seen.contains(&(Context::Modulators, *k));
        assert!(!below, "{context:?} takes {k} from the modulators");
    }
}

#[test]
fn a_set_goes_through_a_file_and_comes_back_the_same() -> Result<()> {
    let (one, two) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let [play, split, dup] = ["transport.play", "edit.split", "edit.duplicate"].map(index);
    let mut m = at(one.path());
    m.bind(play, chord("F13"), false, Clash::Ask)?;
    m.bind(play, chord("Ctrl+Alt+="), true, Clash::Ask)?;
    m.bind(split, chord("Ctrl+D"), false, Clash::Swap)?;
    m.clear(index("edit.snap"))?;
    m.save_set("Left hand – ü")?;
    let file = one.path().join("left.keys.txt");
    m.write_set(&file)?;
    let text = std::fs::read_to_string(&file)?;
    let version = format!("Program: {}\n", env!("CARGO_PKG_VERSION"));
    assert!(text.starts_with("TrackCraft shortcuts 1\n") && text.contains(&version), "{text}");
    assert!(text.contains("transport.play = F13\n") && text.contains("edit.snap =\n"));
    assert!(m.write_set(&file).is_err(), "a file is never replaced");
    assert_eq!(std::fs::read_to_string(&file)?, text);

    let mut other = at(two.path());
    let (set, kept) = other.read_set(&file)?;
    assert_eq!((set.name.as_str(), set.left, kept), ("Left hand – ü", 0, None));
    assert_eq!(other.set(), Some("Left hand – ü"));
    for (i, c) in registry().list.iter().enumerate() {
        assert_eq!(m.keys(i), other.keys(i), "{}", c.id);
    }
    assert_eq!(other.keys(dup), [chord("S")]);
    lawful(&other);
    // Written again it is the same file, and all is there after a new start.
    let again = two.path().join("again.txt");
    at(two.path()).write_set(&again)?;
    assert_eq!(std::fs::read_to_string(&again)?, text);
    // A second time it gets a name of its own.
    assert_eq!(other.read_set(&file)?.0.name, "Left hand – ü 2");
    assert_eq!(other.sets().len(), 2);
    Ok(())
}

#[test]
fn a_file_with_anything_wrong_changes_nothing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut m = at(dir.path());
    m.bind(index("transport.play"), chord("F13"), false, Clash::Ask)?;
    m.save_set("Mine")?;
    let stored = |n: &str| std::fs::read(dir.path().join(n));
    let before = (stored("keys.json")?, stored("key-sets.json")?);
    // The strip has a key that a page on top of it does not.
    let strip = &registry().list;
    let strip = strip.iter().find(|c| c.context == Context::Modulators && !c.defaults.is_empty());
    let strip = strip.unwrap().defaults[0];
    let page = registry().list.iter().find(|c| c.context == Context::Mixer).unwrap();
    let piano = registry().list.iter().find(|c| c.id.starts_with("keys.")).unwrap();
    let many: String = (13..=19).map(|n| format!("edit.split = F{n}\n")).collect();
    let bad: Vec<(&str, String)> = vec![
        ("not a file with", String::new()),
        ("not a file with", "{\"keys\": {}}".into()),
        ("not a file with", "\u{0}\u{1}\u{2}".into()),
        ("not a file with", "TrackCraft shortcuts\nProgram: 1\n".into()),
        ("another version", "TrackCraft shortcuts 2\nProgram: 9\n".into()),
        ("which version", "TrackCraft shortcuts 1\nedit.split = F13\n".into()),
        ("one version", head() + "Program: 2\n"),
        ("a name already", head() + "Name: Two\n"),
        ("expected", head() + "edit.split F13\n"),
        ("expected", head() + "../../etc = F13\n"),
        ("expected", head() + "= F13\n"),
        ("no such key", head() + "edit.split = Ctrl+Bogus\n"),
        ("no such key", head() + "edit.split = Ctrl+\n"),
        ("there twice", head() + "edit.split = F13\nedit.split = F13\n"),
        ("there twice", head() + "edit.split = F13\nedit.split =\n"),
        ("there twice", head() + "edit.split =\nedit.split = F13\n"),
        ("at most 6", head() + &many),
        ("Split", head() + "edit.split = F13\nedit.duplicate = F13\n"),
        ("fixed", head() + "text.accept = F13\n"),
        ("fixed", head() + "text.accept =\n"),
        ("while you type", head() + "help.palette = P\n"),
        ("Esc always", head() + "edit.split = Ctrl+Esc\n"),
        ("no such key", head() + "edit.split = Left Ctrl\n"),
        ("is for", format!("{}{} = {strip}\n", head(), page.id)),
        ("piano is on", format!("{}{} = Shift+A\n", head(), piano.id)),
        ("knows none", head() + "future.thing = F13\n"),
        ("Type a name", "TrackCraft shortcuts 1\nProgram: 1\nName:\n".into()),
        ("have this name", format!("TrackCraft shortcuts 1\nProgram: 1\nName: {PROGRAM}\n")),
        ("Line 3", format!("TrackCraft shortcuts 1\nProgram: 1\nName: {}\n", "x".repeat(41))),
        ("too large", head() + &"#".repeat(1 << 20)),
    ];
    let file = dir.path().join("bad.txt");
    let mut try_it = |data: &[u8], want: &str| -> Result<()> {
        std::fs::write(&file, data)?;
        let e = m.read_set(&file).map(|s| s.0.name).expect_err(want);
        let e = format!("{e:#}");
        assert!(e.contains(want), "{want}: {e}");
        assert_eq!((m.set(), m.label("transport.play")), (Some("Mine"), "F13".into()));
        let now = (stored("keys.json")?, stored("key-sets.json")?);
        assert!(now == before, "{want}");
        Ok(())
    };
    for (want, text) in &bad {
        try_it(text.as_bytes(), want)?;
    }
    try_it(b"TrackCraft shortcuts 1\n\xff\xfe", "not a file with")?;
    // What is no file at all, or never ends.
    for (path, want) in [
        (dir.path().to_path_buf(), "not a file"),
        (dir.path().join("gone"), "cannot be read"),
        (PathBuf::from("/dev/zero"), "not a file"),
    ] {
        let e = format!("{:#}", m.read_set(&path).map(|s| s.0.name).unwrap_err());
        assert!(e.contains(want), "{e}");
    }
    assert!((stored("keys.json")?, stored("key-sets.json")?) == before);
    // Any piece of a good file is refused or lawful, and never a panic.
    let good = head() + "transport.play = F13\nedit.split = Ctrl+D\nedit.duplicate = S\nedit.snap =\n";
    for n in 0..good.len() {
        let mut bytes = good.clone().into_bytes();
        bytes[n] ^= 0x15;
        for text in [good[..n].to_string(), String::from_utf8_lossy(&bytes).into()] {
            if Set::parse(&text, "x").is_ok() {
                std::fs::write(&file, &text)?;
                let mut m = Keymap::default();
                m.read_set(&file)?;
                lawful(&m);
            }
        }
    }
    Ok(())
}

#[test]
fn a_file_from_a_newer_version_is_used_as_far_as_it_is_known() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("Some name.txt");
    let text = "\u{feff}TrackCraft shortcuts 1\r\nProgram: 99.0\r\n# hello\r\n\r\n\
        future.thing = F20\r\nfuture.thing = F21\r\nedit.split = F13\r\n";
    std::fs::write(&file, text)?;
    let mut m = Keymap::default();
    let (set, _) = m.read_set(&file)?;
    // Without a name inside, it is called as the file is.
    assert_eq!((set.name.as_str(), set.left), ("Some name", 1));
    assert_eq!(m.label("edit.split"), "F13");
    lawful(&m);
    Ok(())
}

#[test]
fn sets_are_saved_chosen_copied_renamed_and_deleted() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut m = at(dir.path());
    let [play, split] = ["transport.play", "edit.split"].map(index);
    // Changed keys without a name are never lost.
    m.bind(play, chord("F13"), false, Clash::Ask)?;
    assert!(!dir.path().join("key-sets.json").exists());
    assert!(m.rename_set("x").is_err() && m.delete_set().is_err());
    assert_eq!(m.use_set(None)?.as_deref(), Some("Own keys"));
    assert_eq!((m.changes(), m.set(), &*m.set_name()), (0, None, PROGRAM));
    assert_eq!(m.use_set(None)?, None);
    m.use_set(Some("Own keys"))?;
    assert_eq!(m.label("transport.play"), "F13");
    m.rename_set("Stage")?;
    m.save_set("Studio")?;
    // The set in use follows a change, the other does not.
    m.bind(split, chord("F14"), false, Clash::Ask)?;
    assert_eq!(m.sets(), [("Stage", 1), ("Studio", 2)]);
    for name in ["stage", " STUDIO ", PROGRAM, "", "  ", "a\nb"] {
        assert!(m.save_set(name).is_err(), "{name:?}");
    }
    assert!(m.save_set(&"x".repeat(LONGEST + 1)).is_err());
    m.rename_set("STUDIO")?;
    assert_eq!(m.free_name("Stage"), "Stage 2");
    // Another window sees all of it, and what either does stays.
    let mut other = at(dir.path());
    assert_eq!((other.set(), other.label("edit.split")), (Some("STUDIO"), "F14".into()));
    other.use_set(Some("Stage"))?;
    m.bind(split, chord("F15"), false, Clash::Ask)?;
    assert_eq!((m.set(), m.keys(play)), (Some("Stage"), &[chord("F13")][..]));
    other.use_set(Some("STUDIO"))?;
    assert_eq!(other.label("edit.split"), "F14");
    other.use_set(Some("Stage"))?;
    assert_eq!(other.label("edit.split"), "F15");
    // Reset all leaves the set as it is.
    other.reset_all()?;
    assert_eq!((other.set(), other.changes()), (None, 0));
    other.use_set(Some("Stage"))?;
    assert_eq!(other.changes(), 2);
    assert_eq!(other.delete_set()?, "Stage");
    assert_eq!((other.set(), other.changes()), (None, 0));
    assert!(other.use_set(Some("Stage")).is_err());
    assert_eq!(other.sets(), [("STUDIO", 2)]);
    for _ in 1..MOST_SETS {
        let name = other.free_name("Copy");
        other.save_set(&name)?;
    }
    let e = other.save_set("One more").unwrap_err().to_string();
    assert!(e.contains("64 sets"), "{e}");
    let mut last = at(dir.path());
    last.sets_again();
    assert_eq!(last.sets().len(), MOST_SETS);
    Ok(())
}

#[test]
fn without_sets_the_settings_are_what_they_were() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("keys.json");
    let mut m = at(dir.path());
    m.bind(index("transport.play"), chord("F13"), false, Clash::Ask)?;
    let old = "{\n  \"keys\": {\n    \"transport.play\": [\n      \"F13\"\n    ]\n  },\n  \"version\": 1\n}";
    assert_eq!(std::fs::read_to_string(&path)?, old);
    // A damaged file of sets is copied before it is replaced.
    let sets = dir.path().join("key-sets.json");
    std::fs::write(&sets, "{\"sets\": 7")?;
    m.save_set("Mine")?;
    assert_eq!(std::fs::read_to_string(dir.path().join("key-sets.json.bak")).or_else(
        |_| std::fs::read_to_string(sets.with_extension("json.bak")))?, "{\"sets\": 7");
    // One that is gone leaves the keys in force.
    std::fs::remove_file(&sets)?;
    let m = at(dir.path());
    assert_eq!((m.set(), m.label("transport.play")), (Some("Mine"), "F13".into()));
    Ok(())
}

#[test]
fn keys_that_two_places_share_are_kept_apart() -> Result<()> {
    let list = &registry().list;
    let first = |c: Context| list.iter().position(|x| x.context == c && !x.defaults.is_empty());
    let (strip, page) = (first(Context::Modulators).unwrap(), first(Context::Mixer).unwrap());
    let key = list[strip].defaults[0];
    let mut m = Keymap::default();
    assert_eq!(m.bind(page, key, false, Clash::Ask)?, Bound::Taken(strip));
    m.bind(page, key, false, Clash::Swap)?;
    assert_eq!(m.keys(page), [key]);
    lawful(&m);
    m.reset(strip, Clash::Take)?;
    lawful(&m);
    m.reset_all()?;
    lawful(&m);
    let piano = list.iter().position(|c| c.id.starts_with("keys.")).unwrap();
    assert!(m.bind(piano, chord("B"), false, Clash::Take).is_err());
    m.bind(piano, chord("Ctrl+Alt+Shift+F20"), false, Clash::Ask)?;
    Ok(())
}

#[test]
fn sets_are_worked_from_the_keyboard_and_with_the_pointer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = wide(2)?;
    a.load_keys(Some(dir.path().join("keys.json")));
    a.desk.map.bind(index("edit.split"), chord("F13"), false, Clash::Ask)?;
    see(&mut a);
    a.perform(index("keyset.save"))?;
    let e = a.desk.entry.as_ref().unwrap();
    assert_eq!(e.text, "Own keys");
    a.type_text(&"x".repeat(LONGEST + 9))?;
    assert_eq!(a.desk.entry.as_ref().unwrap().text.len(), LONGEST);
    a.desk.entry.as_mut().unwrap().text.clear();
    a.type_text("Mine")?;
    key(&mut a, "Enter")?;
    assert_eq!(a.desk.map.set(), Some("Mine"));

    // The button on the page of shortcuts, by pointer. The page is below.
    key(&mut a, "Ctrl+F8")?;
    see(&mut a);
    let n = palette::BUTTONS.iter().position(|b| *b == "Shortcut sets").unwrap();
    click(&mut a, Action::Overlay(Spot::Button(n as u8)))?;
    assert_eq!(a.desk.palette.as_ref().unwrap().scope, Scope::KeySets);
    see(&mut a);
    let rows = a.keysets_entries();
    assert_eq!(rows[0].name, PROGRAM);
    assert!(rows[1].name == "Mine" && rows[1].about.starts_with("In use now"));
    assert_eq!(a.desk.palette.as_ref().unwrap().at, 1, "it opens on the one in use");
    key(&mut a, "Up")?;
    key(&mut a, "Enter")?;
    assert_eq!((a.desk.map.set(), a.desk.map.changes()), (None, 0));
    // Rename and delete need a set, and say so.
    let e = a.perform(index("keyset.rename")).unwrap_err().to_string();
    assert!(e.contains("Save the keys as a set first"), "{e}");
    a.keysets_show()?;
    key(&mut a, "Down")?;
    key(&mut a, "Enter")?;
    assert_eq!(a.desk.map.label("edit.split"), "F13");

    a.perform(index("keyset.copy"))?;
    assert_eq!(a.desk.map.set(), Some("Mine 2"));
    let file = dir.path().join("mine.txt");
    a.perform(index("keyset.write"))?;
    key(&mut a, "Ctrl+Backspace")?;
    a.desk.entry.as_mut().unwrap().text.clear();
    a.type_text(&file.display().to_string())?;
    key(&mut a, "Enter")?;
    assert!(file.is_file(), "{}", a.status);
    // Deleting asks, and the safe answer is chosen.
    a.perform(index("keyset.delete"))?;
    key(&mut a, "Enter")?;
    assert_eq!(a.desk.map.set(), Some("Mine 2"));
    a.perform(index("keyset.delete"))?;
    key(&mut a, "Left")?;
    key(&mut a, "Enter")?;
    assert_eq!((a.desk.map.set(), a.desk.map.sets().len()), (None, 1));
    a.perform(index("keyset.read"))?;
    a.desk.entry.as_mut().unwrap().text.clear();
    a.type_text(&file.display().to_string())?;
    key(&mut a, "Enter")?;
    assert_eq!(a.desk.map.set(), Some("Mine 2"));
    a.perform(index("keyset.program"))?;
    assert_eq!(a.desk.map.set_name(), PROGRAM);
    // One that fails says why, and the field stays for another try.
    std::fs::write(&file, "nonsense")?;
    a.perform(index("keyset.read"))?;
    a.desk.entry.as_mut().unwrap().text.clear();
    a.type_text(&file.display().to_string())?;
    let told = key(&mut a, "Enter").map_or_else(|e| format!("{e:#}"), |()| a.status.to_string());
    assert!(told.contains("not a file with shortcuts"), "{told}");
    assert_eq!(a.desk.map.sets().len(), 2);
    Ok(())
}

#[test]
fn sets_of_shortcuts_are_out_of_reach_of_the_network() {
    let all: Vec<_> = registry().list.iter().filter(|c| c.id.starts_with("keyset.")).collect();
    assert_eq!(all.len(), 8);
    for c in all {
        assert!(!allowed(&c.id) && c.defaults.is_empty(), "{}", c.id);
    }
}
