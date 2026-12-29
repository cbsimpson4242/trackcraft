// SPDX-License-Identifier: GPL-3.0-or-later
//! The Sync page and the mark in the transport, as someone uses them.
use super::*;
use crate::studio::commands;

fn press(a: &mut Studio, label: &str, d: i32) -> Result<()> {
    a.refresh_tools(900.);
    let k = a.panel.tools.iter().position(|t| t.label == label);
    a.adjust(k.with_context(|| format!("no {label}"))?, d)?;
    a.refresh_tools(900.);
    Ok(())
}
fn value(a: &Studio, label: &str) -> String {
    let t = a.panel.tools.iter().find(|t| t.label == label);
    t.map(|t| t.value.clone()).unwrap_or_default()
}

#[test]
fn the_page_turns_a_session_on_and_off_and_keeps_the_choice() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("sync.json");
    let mut a = Studio::new(None)?;
    a.load_sync(Some(path.clone()));
    assert!(a.sync_mark().is_none() && !path.exists());
    // From the palette, and from the settings.
    a.perform(commands::index("go.sync"))?;
    assert_eq!(a.sheet(), Some(super::super::controls::Sheet::Sync));
    a.perform(commands::index("go.settings"))?;
    press(&mut a, "Sync", 1)?;
    assert_eq!(value(&a, "Take part"), "Off");
    assert_eq!(value(&a, "Members"), "–");
    press(&mut a, "Take part", 1)?;
    assert_eq!(value(&a, "Take part"), "On");
    let mark = a.sync_mark().unwrap();
    assert!(mark.name == "Session" && !mark.locked);
    // A session of one, after it has listened for a while.
    let join = |a: &mut Studio| -> Result<()> {
        let begin = Instant::now();
        while !a.sync.meet.joined() {
            assert!(begin.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(10));
            a.tick()?;
        }
        Ok(())
    };
    join(&mut a)?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Members"), "1");
    assert_eq!(value(&a, "Session tempo"), "120 BPM");
    assert!(a.sync_mark().unwrap().locked);
    press(&mut a, "Session tempo", 1)?;
    a.tick()?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Session tempo"), "121 BPM");
    assert_eq!(a.now.session.bpm, 121);
    press(&mut a, "Start together", 1)?;
    press(&mut a, "Tempo map", -1)?;
    assert_eq!(value(&a, "Tempo map"), "Others lead");
    // Every reading says what it is.
    let all: Vec<_> = a.panel.tools.iter().map(|t| t.label.clone()).collect();
    let away = ["Take part", "MIDI clock and code", "Back to session"];
    for label in all.iter().filter(|l| !away.contains(&l.as_str())) {
        a.status.clear();
        press(&mut a, label, 1)?;
        assert!(!a.status.is_empty(), "{label}");
        // Another reach is another session to look for.
        join(&mut a)?;
    }
    // Another start of the program finds all of it as it was.
    let mut b = Studio::new(None)?;
    b.load_sync(Some(path.clone()));
    assert!(b.sync.meet.on() && b.sync.prefs == a.sync.prefs);
    press(&mut a, "Take part", 1)?;
    assert!(a.sync_mark().is_none() && !a.sync.meet.on());
    let mut b = Studio::new(None)?;
    b.load_sync(Some(path));
    assert!(!b.sync.meet.on());
    press(&mut a, "Back to session", 1)?;
    assert_eq!(a.sheet(), Some(super::super::controls::Sheet::Session));
    Ok(())
}

#[test]
fn the_first_bar_can_lie_anywhere_on_the_time_code() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.perform(commands::index("go.sync-midi"))?;
    assert_eq!(a.sheet(), Some(super::super::controls::Sheet::SyncMidi));
    a.refresh_tools(900.);
    press(&mut a, "Rate", 1)?;
    assert_eq!(value(&a, "Rate"), "29.97 drop");
    press(&mut a, "Song begins at", 1)?;
    let entry = a.desk.entry.as_ref().map(|e| e.text.clone());
    assert_eq!(entry.as_deref(), Some("00:00:00;00"));
    a.entry_key("\u{1b}")?;
    // A number that this rate leaves out is not one.
    assert!(a.code_start_typed("00:01:00:00").is_err());
    assert!(a.code_start_typed("nine").is_err());
    a.code_start_typed("01:00:00:00")?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Song begins at"), "01:00:00;00");
    assert_eq!(a.sync.prefs.tape().start, 107_892);
    press(&mut a, "Dropout", -1)?;
    assert_eq!(value(&a, "Dropout"), "5 frames");
    // Without a port there is nothing to choose, and it says so.
    a.control.ports = Default::default();
    a.refresh_tools(900.);
    press(&mut a, "Takes", 1)?;
    assert_eq!(value(&a, "Takes"), "Tempo");
    press(&mut a, "Back to Sync", 1)?;
    assert_eq!(a.sheet(), Some(super::super::controls::Sheet::Sync));
    Ok(())
}
