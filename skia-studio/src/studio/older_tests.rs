// SPDX-License-Identifier: GPL-3.0-or-later
//! What still names a page or a command that is gone reaches the one of today.
use super::{
    super::{
        commands::Run,
        control::net::host::allowed,
        displays,
        keymap::sets::Set,
        pins,
        shell_tests::{key, see, wide},
        *,
    },
    *,
};
use crate::bridge::Tab;

const GRID: Tab = Tab::Tools(9);

fn id(name: &str) -> String {
    let i = registry().find(name).unwrap_or_else(|| panic!("{name}"));
    registry().list[i].id.to_string()
}
fn index(name: &str) -> usize {
    registry().find(name).unwrap()
}
fn chords(keys: &[&str]) -> Vec<Chord> {
    keys.iter().map(|k| Chord::parse(k).unwrap()).collect()
}
fn from(text: &str) -> Keymap {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("keys.json");
    std::fs::write(&path, format!(r#"{{"version": 1, "keys": {{{text}}}}}"#)).unwrap();
    Keymap::load(path).0
}

#[test]
fn every_older_name_reaches_a_command_of_today_and_none_is_used_again() {
    let mut seen = std::collections::BTreeSet::new();
    for (old, new, had) in super::NAMES {
        assert!(seen.insert(old), "{old} is there twice");
        // It is not in the list, so the palette and the shortcuts page have it
        // no more, and what it stands for is no older name itself.
        assert!(registry().list.iter().all(|c| c.id != old), "{old} is back");
        assert_eq!(id(old), new);
        assert!(now(new).is_none() && now(old) == Some(new));
        assert!(had.is_empty() || Chord::parse(had).is_some(), "{old}");
        // A message from the network gets no further with it.
        assert_eq!(allowed(old), allowed(new), "{old}");
    }
    assert!(!registry().list.iter().any(|c| c.id.starts_with("launch.")));
    for (old, new) in super::PAGES {
        assert!(page(old) == new && page(new) == new);
        assert!(displays::page_of(old) == displays::page_of(new));
        assert!(displays::page_of(old).is_some());
    }
}

#[test]
fn the_keys_of_the_older_pages_open_those_of_today() -> Result<()> {
    let map = Keymap::default();
    assert_eq!(map.keys(index("go.launcher")), chords(&["F10", "F5"]));
    for k in ["F5", "F10"] {
        let mut a = wide(4)?;
        see(&mut a);
        key(&mut a, k)?;
        assert!(a.tab == GRID, "{k}");
    }
    Ok(())
}

#[test]
fn keys_that_somebody_chose_for_an_older_command_go_along() {
    let grid = index("go.launcher");
    // Nothing chosen: those of the program.
    assert_eq!(from("").keys(grid), chords(&["F10", "F5"]));
    // One more beside F5, and one in place of it.
    let m = from(r#""go.launch": ["F5", "F13"]"#);
    assert_eq!(m.keys(grid), chords(&["F10", "F5", "F13"]));
    let m = from(r#""go.launch": ["F13"]"#);
    assert_eq!(m.keys(grid), chords(&["F10", "F13"]));
    let m = from(r#""go.launch": []"#);
    assert_eq!(m.keys(grid), chords(&["F10"]));
    // Keys of the page of today stay as they were chosen.
    let m = from(r#""go.launcher": ["F14"], "go.launch": ["F13"]"#);
    assert_eq!(m.keys(grid), chords(&["F14", "F13"]));
    // F5 that somebody gave to something else stays there.
    let m = from(r#""go.launch": [], "edit.split": ["F5"]"#);
    assert_eq!(m.keys(index("edit.split")), chords(&["F5"]));
    assert_eq!(m.keys(grid), chords(&["F10"]));
    let m = from(r#""edit.split": ["F5"]"#);
    assert_eq!(m.keys(index("edit.split")), chords(&["F5"]));
    assert_eq!(m.keys(grid), chords(&["F10"]));
    // A key that is taken where the command of today works takes nothing away.
    let space = index("transport.play");
    let had = from("").keys(space).to_vec();
    let m = from(r#""launch.slot.pin-clip": ["Space"]"#);
    assert_eq!(m.keys(space), had);
    let m = from(r#""launch.slot.length": ["F13"]"#);
    assert_eq!(m.keys(index("launcher.set.length")), chords(&["F13"]));
}

#[test]
fn what_is_kept_from_older_names_is_written_with_those_of_today() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("keys.json");
    let old = r#"{"version": 1, "keys": {"go.launch": ["F13"], "future.thing": ["F14"]}}"#;
    std::fs::write(&path, old)?;
    let (mut m, note) = Keymap::load(path.clone());
    assert!(note.is_none(), "{note:?}");
    assert_eq!(std::fs::read_to_string(&path)?, old, "looking changes nothing");
    m.bind(index("edit.split"), Chord::parse("F15").unwrap(), false, keymap::Clash::Ask)?;
    let text = std::fs::read_to_string(&path)?;
    assert!(text.contains("go.launcher") && !text.contains("\"go.launch\""), "{text}");
    assert!(text.contains("future.thing"), "{text}");
    let again = Keymap::load(path).0;
    assert_eq!(again.keys(index("go.launcher")), chords(&["F10", "F13"]));
    Ok(())
}

#[test]
fn files_with_sets_of_keys_know_older_names() -> Result<()> {
    let head = "TrackCraft shortcuts 1\nProgram: 1\nName: Mine\n";
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("set.txt");
    std::fs::write(&file, format!("{head}go.launch = F13\n"))?;
    let mut m = Keymap::default();
    m.read_set(&file)?;
    assert_eq!(m.keys(index("go.launcher")), chords(&["F10", "F13"]));
    // A key that is none is refused as in any other line.
    assert!(Set::parse(&format!("{head}go.launch = Ctrl+Bogus\n"), "x").is_err());
    Ok(())
}

#[test]
fn pinned_buttons_follow_and_stand_once() {
    let list = ["go.launch", "transport.play", "launch.slot.pin-clip", "go.launcher"];
    let kept = pins::Kept {
        list: list.map(String::from).to_vec(),
        ..Default::default()
    };
    let bar = pins::Bar::again(&kept);
    assert_eq!(bar.kept.list, ["go.launcher", "transport.play", "launcher.pin"]);
    assert_eq!(bar.commands().len(), 3);
}

#[test]
fn controllers_and_scripts_reach_the_commands_of_today() -> Result<()> {
    let mut a = wide(4)?;
    see(&mut a);
    a.control_command("go.launch");
    assert!(a.tab == GRID, "{}", a.status);
    let before = a.live.slot;
    a.control_command("launch.slot.scene");
    assert_eq!(a.live.slot, before + 1, "{}", a.status);
    a.control_command("launch.playback.midi-pads");
    assert!(a.live.pads, "{}", a.status);
    // None of them is a control on a page any more.
    let gone = |(_, new, _): &Name| !matches!(registry().list[index(new)].run, Run::Control(..));
    assert!(NAMES.iter().all(gone));
    Ok(())
}
