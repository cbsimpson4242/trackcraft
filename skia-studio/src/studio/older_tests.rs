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
use crate::{
    audio::modulation::{Home, Kind, Modulator},
    bridge::Tab,
    session::interchange::Fate,
};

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
    let gone = |id: &str| id.starts_with("launch.") || id.starts_with("mix.");
    assert!(!registry().list.iter().any(|c| gone(&c.id)));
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
    assert_eq!(map.keys(index("go.mixer")), chords(&["2", "F6"]));
    let mut a = wide(4)?;
    see(&mut a);
    key(&mut a, "F6")?;
    assert!(a.tab == Tab::Mixer);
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
    // The grid has commands of its own where that page had controls.
    let gone = |(_, new, _): &Name| !matches!(registry().list[index(new)].run, Run::Control(..));
    assert!(NAMES.iter().filter(|n| n.0.starts_with("launch.")).all(gone));
    Ok(())
}

// ---------------------------------------------------------- older projects

const OLD: [&str; 12] = [
    "groups", "ducked", "rooms", "sines", "desk", "kept", "comps", "comps-kept", "sheets",
    "sheets-deep", "sheets-desk", "sheets-kept",
];

/// The editor with an older project open, and the file as it was.
fn opened(name: &str) -> Result<(Studio, Vec<u8>)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.tcs");
    let bytes = audio::older_tests::project(name)?;
    std::fs::write(&path, &bytes)?;
    let mut a = wide(1)?;
    a.open_project(&path)?;
    see(&mut a);
    Ok((a, bytes))
}
fn saved(a: &Studio) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("saved.tcs");
    a.now.session.save(&path, false)?;
    Ok(std::fs::read(&path)?)
}

#[test]
fn looking_at_an_older_project_changes_nothing() -> Result<()> {
    for name in OLD {
        let (mut a, bytes) = opened(name)?;
        for page in ["go.devices", "go.mixer", "go.launcher", "go.inserts", "go.routing", "go.modulators", "go.automation", "go.sound", "view.inspect"] {
            a.perform(index(page))?;
            see(&mut a);
        }
        for i in 0..a.now.session.tracks.len() {
            a.action(Select(i))?;
            see(&mut a);
        }
        assert!(a.undo.is_empty() && !a.dirty() && a.now.session.has_old_parts(), "{name}");
        assert!(saved(&a)? == bytes, "{name}");
    }
    Ok(())
}

#[test]
fn bringing_a_project_up_to_date_is_one_step() -> Result<()> {
    for name in OLD {
        let (mut a, bytes) = opened(name)?;
        assert_eq!(a.renew_refusal(), None);
        a.perform(index("file.renew"))?;
        see(&mut a);
        let kept = name.ends_with("kept");
        assert_eq!(a.now.session.has_old_parts(), kept, "{name}");
        // One number of takes stood on a single track, which is put right.
        let some = !["kept", "sheets-kept"].contains(&name);
        assert_eq!(a.undo.len(), usize::from(some), "{name}");
        // What stays says why.
        assert!(!a.status.is_empty() && a.status.contains("stayed") == kept, "{}", a.status);
        let told = &a.exchange.last.as_ref().unwrap().1;
        let stayed = told.0.iter().filter(|l| l.0 == Fate::Stayed).count();
        assert!(!told.0.is_empty() && (stayed > 0) == kept, "{name}");
        assert_eq!(a.renew_refusal().is_some(), !kept, "{name}");
        if some {
            a.action(Undo)?;
        }
        assert!(saved(&a)? == bytes, "{name}");
    }
    Ok(())
}

#[test]
fn the_first_edit_of_an_older_part_brings_it_up_to_date() -> Result<()> {
    let (mut a, bytes) = opened("rooms")?;
    let edit = |a: &mut Studio, f: &dyn Fn(&mut Session)| -> Result<()> {
        let base = a.now.clone();
        f(&mut a.now.session);
        a.commit(base);
        a.rebuild()
    };
    // Something else leaves it as it is.
    edit(&mut a, &|s| s.tracks[1].lane.volume = 0.3)?;
    assert!(a.now.session.has_old_parts());
    a.action(Undo)?;
    assert!(saved(&a)? == bytes);
    edit(&mut a, &|s| s.tracks[1].lane.send = 0.2)?;
    assert!(!a.now.session.has_old_parts() && a.undo.len() == 1, "{}", a.status);
    let l = &a.now.session.tracks[1].lane;
    assert_eq!((l.send, l.routing.sends[0].level), (0., 0.2));
    a.action(Undo)?;
    assert!(saved(&a)? == bytes);
    a.action(Redo)?;
    assert!(!a.now.session.has_old_parts());
    Ok(())
}

/// A page that shows the curve of an older setting shows that of its successor
/// afterwards, and what plays has the new buses.
/// Who wants to know what moves a sound is not told that nothing does.
#[test]
fn modulators_beside_a_sheet_turn_it_over() -> Result<()> {
    let (mut a, bytes) = opened("sheets")?;
    a.perform(index("go.sound"))?;
    a.sound.page = 0;
    see(&mut a);
    assert!(a.sway_older() && a.sway_chips().is_empty());
    // To ask for what moves a setting goes to the modulator that it has now, or
    // adds the first one, and turns the sheet over in the same step.
    let (mut there, mut added) = (0, 0);
    let mut new = a.now.session.clone();
    new.bring_up_to_date();
    let now = new.tracks[0].lane.modulation.list.len();
    let modules = a.now.session.tracks[0].lane.sound.len();
    for (module, param) in (0..modules).flat_map(|m| (0..4).map(move |p| (m, p))) {
        (a.sound.module, a.sound.param) = (module, param);
        see(&mut a);
        let i = a.sound_tools().iter().position(|t| t.label == "Modulate").unwrap();
        a.adjust(i, 1)?;
        see(&mut a);
        assert!(!a.now.session.has_old_parts() && !a.sway_older());
        assert_eq!(a.undo.len(), 1, "{module} {param}: {}", a.status);
        match a.now.session.tracks[0].lane.modulation.list.len() {
            n if n == now => there += 1,
            n => {
                assert_eq!(n, now + 1);
                added += 1;
            }
        }
        a.action(Undo)?;
        assert!(saved(&a)? == bytes && a.sway_older());
        a.perform(index("go.sound"))?;
    }
    assert!(there > 0 && added > 0, "{there} {added}");
    // One more beside them brings the others to light, in the same step.
    let base = a.now.clone();
    let new = Modulator::new(Kind::Lfo, Home::Track);
    a.now.session.tracks[0].lane.modulation.add(new)?;
    a.commit(base);
    a.rebuild()?;
    assert!(!a.now.session.has_old_parts() && a.undo.len() == 1);
    assert!(a.now.session.tracks[0].lane.modulation.list.len() > 1);
    a.action(Undo)?;
    assert!(saved(&a)? == bytes);
    Ok(())
}

#[test]
fn an_edit_of_an_older_curve_goes_on_with_its_successor() -> Result<()> {
    use audio::automation::{Owner, Param};
    let (mut a, _) = opened("rooms")?;
    // A curve that was not there.
    a.automate(Owner::Track(0), Param::Room)?;
    a.tick()?;
    assert!(!a.now.session.has_old_parts(), "{}", a.status);
    let today = |a: &Studio, i: usize| a.now.session.successor(Owner::Track(i), &Param::Room).map(|m| m.to);
    assert!(a.curve_param().is_some() && a.curve_param() == today(&a, 0), "{:?}", a.curve_param());
    // One that plays, with another point in it.
    let (mut a, _) = opened("rooms")?;
    let has = |i: &usize| a.now.session.tracks[*i].lane.curves.iter().any(|c| c.param == Param::Room);
    let i = (0..5).find(has).context("no curve of a room")?;
    let buses = a.now.session.routing.buses.len();
    a.looping = false;
    let (p, mut l) = audio::Playback::silent(&a.now.session, 0, false)?;
    a.play = Some(p);
    a.action(Select(i))?;
    a.automate(Owner::Track(i), Param::Room)?;
    assert!(a.now.session.has_old_parts() && a.undo.is_empty());
    see(&mut a);
    let area = a.hits.iter().rev().find(|h| h.action == Curve);
    let h = *area.context("no graph")?;
    a.press(h.x + h.w * 0.6, h.y + h.h * 0.3)?;
    a.release()?;
    a.tick()?;
    assert!(!a.now.session.has_old_parts() && a.undo.len() == 1, "{}", a.status);
    assert!(a.curve_param().is_some() && a.curve_param() == today(&a, i), "{:?}", a.curve_param());
    assert!(a.now.session.routing.buses.len() > buses);
    for _ in 0..40 {
        l.hear(800);
        a.tick()?;
    }
    let p = a.play.as_ref().context("stopped")?;
    let heard = (buses..a.now.session.routing.buses.len()).any(|n| p.levels().bus(n) > 0.);
    assert!(heard, "the new buses are silent");
    drop(l);
    Ok(())
}

#[test]
fn places_of_controllers_and_addresses_reach_the_successors() -> Result<()> {
    use audio::automation::{Owner, Param};
    let (mut a, _) = opened("desk")?;
    let list = [(1, Param::Room), (2, Param::Tremolo), (3, Param::AutoPan)];
    let before: Vec<_> = list.iter().map(|(i, p)| a.param_now(Owner::Track(*i), p)).collect();
    a.perform(index("file.renew"))?;
    for ((i, p), was) in list.iter().zip(before) {
        let owner = Owner::Track(*i);
        let now = a.param_now(owner, p).context("gone")?;
        assert!((now - was.unwrap()).abs() < 1e-5, "{p:?}: {was:?} {now}");
        // A controller that turns it moves what stands in for it.
        let (to, _) = a.now.session.of_today(owner, p.clone(), 0.5);
        assert!(!session::older::is_old(&to), "{p:?}");
        let all = a.addresses(owner);
        let mine = all.iter().filter(|x| x.1 == *p).count();
        assert_eq!(mine, 1, "{p:?}");
    }
    Ok(())
}

/// A knob that somebody has on the room goes on working in a project that
/// never had one: what it asks for is made once, and all of a turn is a step.
#[test]
fn a_knob_for_an_older_setting_makes_what_does_it_now() -> Result<()> {
    use audio::automation::{Owner, Param};
    for p in [Param::Room, Param::Tremolo, Param::AutoPan] {
        let mut a = Studio::new(None)?;
        let owner = Owner::Track(0);
        for v in [0., 0.1, 0.3, 0.6] {
            a.param_moved(owner, p.clone(), v)?;
            assert!(!a.now.session.has_old_parts(), "{p:?} at {v}");
            let now = a.param_now(owner, &p).context("gone")?;
            assert!((now - v).abs() < 1e-5, "{p:?}: {now} at {v}");
            assert_eq!(a.undo.len(), usize::from(v > 0.), "{p:?} at {v}");
        }
        a.action(Undo)?;
        assert_eq!(a.param_now(owner, &p), Some(0.), "{p:?}");
    }
    Ok(())
}

/// A template of an earlier release begins a project as it is, and is never
/// written itself. What was old in it follows with the first use.
#[test]
fn templates_from_before_are_used_and_left_alone() -> Result<()> {
    let root = tempfile::tempdir()?;
    let bytes = audio::older_tests::project("desk")?;
    let path = root.path().join("Templates/Old desk.tcs");
    std::fs::create_dir_all(path.parent().context("No folder")?)?;
    std::fs::write(&path, &bytes)?;
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(root.path().into());
    assert_eq!(a.templates().len(), 1);
    a.template_open("Old desk")?;
    see(&mut a);
    assert!(a.now.session.has_old_parts());
    a.perform(index("file.renew"))?;
    assert!(!a.now.session.has_old_parts(), "{}", a.status);
    assert!(std::fs::read(&path)? == bytes);
    Ok(())
}
