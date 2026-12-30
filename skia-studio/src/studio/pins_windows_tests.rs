// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar of pinned commands in every arrangement of windows.
use super::*;
use pins::Part;

fn button(id: &str) -> Action {
    Action::Pins(Part::Button(commands::index(id) as u16))
}
fn made(profile: &str) -> Result<Studio> {
    let mut a = wide(4)?;
    a.windows_start(TWO.to_vec());
    a.windows_use(profile)?;
    side_by_side(&mut a);
    seen(&mut a);
    Ok(a)
}
fn pin(a: &mut Studio, w: usize, id: &str) -> Result<()> {
    a.window_enter(a.window_ids()[w]);
    a.pins_toggle(commands::index(id))
}

#[test]
fn every_window_of_every_profile_has_a_bar_of_its_own() -> Result<()> {
    const IDS: [&str; 3] = ["track.mute", "track.solo", "track.solo-safe"];
    for profile in PROFILES {
        let mut a = made(profile)?;
        let count = a.window_ids().len();
        for (w, id) in IDS.iter().enumerate().take(count) {
            pin(&mut a, w, id)?;
        }
        for size in SIZES {
            for (w, own) in IDS.iter().enumerate().take(count) {
                all(&mut a, size);
                let hits = a.window_hits(w);
                let bar = |h: &&Hit| matches!(h.action, Action::Pins(_));
                let buttons = |h: &&Hit| matches!(h.action, Action::Pins(Part::Button(_)));
                let mine: Vec<Action> = hits.iter().filter(buttons).map(|h| h.action).collect();
                assert_eq!(mine, [button(own)], "{profile:?}, window {w}");
                // Nothing lies over it, and it covers nothing of the pages.
                for h in hits.iter().filter(bar) {
                    let (x, y) = middle(*h);
                    let over = |t: &&Hit| x >= t.x && x < t.x + t.w && y >= t.y && y < t.y + t.h;
                    let top = hits.iter().rfind(over).map(|t| t.action);
                    let ground = h.action == Action::Pins(Part::Ground);
                    assert!(top == Some(h.action) || ground, "{profile:?}: {top:?} over {h:?}");
                    assert!(h.y >= 0. && h.y + h.h <= size.1 as f32);
                }
            }
        }
        // By pointer and by keys, in each window.
        for (w, own) in IDS.iter().enumerate().take(count) {
            let before = a.now.session.tracks[a.now.track].lane.clone();
            tap(&mut a, w, button(own))?;
            let once = a.now.session.tracks[a.now.track].lane.clone();
            assert!(once != before, "{profile:?}, {own} by pointer");
            a.window_enter(a.window_ids()[w]);
            run(&mut a, "pins.focus")?;
            press(&mut a, w, "Enter")?;
            seen(&mut a);
            let twice = a.now.session.tracks[a.now.track].lane.clone();
            assert!(twice == before, "{profile:?}, {own} by key");
        }
    }
    Ok(())
}

#[test]
fn bars_are_kept_with_the_windows_and_cost_nothing_where_there_are_none() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let mut a = wide(2)?;
    a.load_settings(Some(file.clone()));
    a.windows_start(TWO.to_vec());
    a.windows_use("dual-mixer")?;
    seen(&mut a);
    a.windows_keep();
    assert!(!std::fs::read_to_string(&file)?.contains("pins"));
    pin(&mut a, 0, "track.mute")?;
    pin(&mut a, 0, "track.solo-safe")?;
    pin(&mut a, 1, "stems.split")?;
    a.windows_keep();
    let lists = |a: &mut Studio| -> Vec<Vec<String>> {
        let ids = a.window_ids();
        let list = |id: u32| {
            a.window_enter(id);
            a.desk.pins.kept.list.clone()
        };
        ids.into_iter().map(list).collect()
    };
    let want = lists(&mut a);
    assert_eq!(want, [vec!["track.mute", "track.solo-safe"], vec!["stems.split"]]);
    let mut b = wide(2)?;
    b.load_settings(Some(file.clone()));
    b.windows_start(TWO.to_vec());
    seen(&mut b);
    assert_eq!(lists(&mut b), want);
    // The main window takes its bar along to a profile that has none yet.
    b.window_enter(b.window_ids()[0]);
    b.windows_use("")?;
    seen(&mut b);
    assert_eq!(lists(&mut b), want[..1]);
    pin(&mut b, 0, "view.theme")?;
    b.windows_use("dual-mixer")?;
    seen(&mut b);
    assert_eq!(lists(&mut b), want, "each profile has its own");
    b.windows_use("")?;
    seen(&mut b);
    assert_eq!(lists(&mut b)[0].len(), 3);
    b.windows_keep();
    // One window alone keeps it as well.
    let mut c = wide(2)?;
    c.load_settings(Some(file));
    c.windows_start(TWO.to_vec());
    seen(&mut c);
    assert_eq!(lists(&mut c)[0].len(), 3);
    Ok(())
}
