// SPDX-License-Identifier: GPL-3.0-or-later
//! The walk that the help page of the devices describes, with keys alone: an
//! instrument and two effects are added, one is moved, one is replaced and one
//! is taken away.
use super::*;

/// Type into the browser and take the first result. Results may still be on
/// their way when Enter comes, and then it is pressed again.
fn take(app: &mut Run, press: &mut impl FnMut(&[&str]), word: &str, says: &str) {
    app.until_end("Esc cancels");
    for c in word.chars() {
        press(&[&c.to_string()]);
    }
    press(&["Return"]);
    let end = Instant::now() + MOST;
    loop {
        let line = app.until("STATUS ");
        if line.starts_with(&format!("STATUS {says}")) {
            return;
        }
        assert!(Instant::now() < end, "{word} was not found");
        if line.contains("still being read") || line.contains("Nothing matches") {
            std::thread::sleep(Duration::from_millis(200));
            press(&["Return"]);
        }
    }
}
fn a_first_chain(home: &Path, mut app: Run, mut press: impl FnMut(&[&str])) {
    app.until("STATUS ");
    // The keys go to the list of devices, and then to the row.
    press(&["ctrl+shift+1", "ctrl+shift+1"]);
    app.until("STATUS This track has no devices yet");
    press(&["Insert"]);
    take(&mut app, &mut press, "organ", "Organ");
    press(&["Insert"]);
    take(&mut app, &mut press, "saturator", "Saturator");
    press(&["Insert"]);
    take(&mut app, &mut press, "reverb", "Reverb");
    app.until("STEPS 3");
    press(&["alt+Left"]);
    app.until("STEPS 4");
    press(&["shift+Insert"]);
    take(&mut app, &mut press, "chorus", "Chorus stands where Reverb was");
    app.until("STEPS 5");
    press(&["Right", "Delete"]);
    app.until("STEPS 6");
    press(&["ctrl+s"]);
    app.until("STATUS Saved");
    press(&["ctrl+e"]);
    app.until("STATUS Exported");
    drop(app);

    let s = Session::open(&home.join("mix.tcs")).unwrap();
    let lane = &s.tracks[0].lane;
    let plays = lane.sequence.as_ref().and_then(|q| q.patch.as_ref());
    assert_eq!(plays.map(|p| p.kind), Some(instruments::Kind::Organ));
    let kinds: Vec<_> = lane.sound.modules.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [Kind::Chorus]);
    as_exported(home, &s);
}
#[test]
fn a_chain_is_built_and_changed_in_the_row_on_x11() {
    let Some(x) = Xvfb::open("1500x950x24") else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let app = on_x(&x, home.path(), Some(&tone(home.path())));
    a_first_chain(home.path(), app, |keys| by_x(&x, keys));
}
#[test]
fn a_chain_is_built_and_changed_in_the_row_on_wayland() {
    let Some(mut w) = Sway::sized(1500, 950) else {
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let mut hand = hand(&mut w);
    let app = on_wayland(&w, home.path(), Some(&tone(home.path())));
    a_first_chain(home.path(), app, |keys| by_hand(&mut hand, keys));
}
