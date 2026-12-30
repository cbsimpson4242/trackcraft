// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools, the page with the stretch modes, the Keys page, fingers and the ring
//! where there are several windows, or panes that share one.
use super::*;
use crate::studio::{
    curves,
    tools::{Editor, Tool as Hand},
    touch::{ring::Under, tests as fingers, Part as Touched},
};

fn enter(a: &mut Studio, w: usize) {
    a.window_enter(a.window_ids()[w]);
}
/// A program that keeps its windows in this file.
fn kept(file: &std::path::Path) -> Result<Studio> {
    let mut a = wide(4)?;
    a.load_settings(Some(file.to_path_buf()));
    a.windows_start(TWO.to_vec());
    side_by_side(&mut a);
    seen(&mut a);
    Ok(a)
}
/// Two windows of the profile for editing on two displays.
fn two(a: &mut Studio) -> Result<()> {
    a.windows_use("dual-edit")?;
    side_by_side(a);
    seen(a);
    Ok(())
}
const EDITORS: [Editor; 4] = [Editor::Arrange, Editor::Notes, Editor::Audio, Editor::Curve];
fn in_hand(a: &Studio) -> [Option<Hand>; 4] {
    EDITORS.map(|e| a.tool_of(e))
}

/// One window draws while another selects. Each keeps its tools, also over the
/// end of the program and while another profile is used.
#[test]
fn every_window_has_its_own_tools_and_a_profile_remembers_them() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let mut a = kept(&file)?;
    let usual = in_hand(&a);
    a.windows_keep();
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    assert!(
        !text.contains("\"tools\""),
        "nothing is written for the usual tools"
    );
    two(&mut a)?;
    enter(&mut a, 0);
    a.tool_pick(Editor::Arrange, Hand::Knife)?;
    a.tool_pick(Editor::Notes, Hand::Eraser)?;
    let first = in_hand(&a);
    enter(&mut a, 1);
    assert_eq!(in_hand(&a), usual, "the other window has the usual ones");
    a.tool_pick(Editor::Arrange, Hand::Time)?;
    a.tool_pick(Editor::Audio, Hand::Pencil)?;
    a.tool_pick(Editor::Curve, Hand::Pencil)?;
    a.tool_pick(Editor::Notes, Hand::Pointer)?;
    let second = in_hand(&a);
    assert!(first != second && first != usual);
    for _ in 0..2 {
        enter(&mut a, 0);
        assert_eq!(in_hand(&a), first);
        enter(&mut a, 1);
        assert_eq!(in_hand(&a), second);
        seen(&mut a);
    }
    // The panes of one window share them.
    for pane in 0..a.windows.list[1].panes.len() {
        a.window_pane(1, pane);
        assert_eq!(in_hand(&a), second);
    }
    a.windows_use("small")?;
    seen(&mut a);
    two(&mut a)?;
    enter(&mut a, 1);
    assert_eq!(in_hand(&a), second);
    a.windows_keep();
    drop(a);
    let mut b = kept(&file)?;
    for (w, want) in [(0, first), (1, second)] {
        enter(&mut b, w);
        assert_eq!(in_hand(&b), want, "window {w}");
    }
    Ok(())
}

/// The page with every way to stretch stays with the window that it was opened
/// in, beside the audio of a clip and beside its events, and so does the page
/// with keys for ten fingers.
#[test]
fn the_stretch_page_and_the_keys_page_belong_to_their_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for events in [false, true] {
        let file = dir.path().join(format!("{events}.json"));
        let mut a = kept(&file)?;
        two(&mut a)?;
        // The first one has a page of its own below its arrangement.
        a.windows.list[0].panes[0].show = Show::Both;
        let sound = |c: &session::Clip| !c.is_blank() && c.notes.is_none();
        let all = &a.now.session.tracks;
        let i = all
            .iter()
            .position(|t| !t.takes_notes() && t.lane.clips.iter().any(sound));
        let i = i.context("no audio")?;
        let j = a.now.session.tracks[i]
            .lane
            .clips
            .iter()
            .position(sound)
            .unwrap();
        for w in [0, 1] {
            enter(&mut a, w);
            (a.now.track, a.now.clip) = (i, j);
            run(&mut a, "go.notes")?;
            a.arrange.focus = false;
        }
        enter(&mut a, 1);
        if events {
            run(&mut a, "audio.events")?;
        }
        run(&mut a, "stretch.page")?;
        seen(&mut a);
        assert!(a.stretch_shown(), "{}", a.status);
        let want = ["Stretch modes", "Stretch modes of events"][usize::from(events)];
        assert!(
            titles(&a)[1].starts_with(&format!("{want}, ")),
            "{:?}",
            titles(&a)
        );
        enter(&mut a, 0);
        assert!(!a.stretch_shown());
        assert!(!a.layers_below().contains(&commands::Context::Stretch));
        run(&mut a, "go.keys")?;
        seen(&mut a);
        let named = titles(&a);
        assert!(named[0].ends_with("Keys"), "{named:?}");
        enter(&mut a, 1);
        assert!(a.stretch_shown() && a.events.open == events);
        let first = a.layers_below().first().copied();
        assert_eq!(first, Some(commands::Context::Stretch));
        a.windows_keep();
        drop(a);
        let b = kept(&file)?;
        assert_eq!(titles(&b), named);
    }
    Ok(())
}

/// The first part of a window whose hit is this one.
fn part(a: &mut Studio, w: usize, what: Action) -> Option<Hit> {
    a.window_hits(w).into_iter().rfind(|h| h.action == what)
}
/// Rest a finger on a place in a window.
fn rest(a: &mut Studio, ms: u64, (x, y): (f32, f32)) -> Result<()> {
    let up = ms + 900;
    fingers::hand(
        a,
        &format!("{ms} down finger 1 {x} {y}\n{up} up finger 1 {x} {y}"),
    )
}
/// In every window and pane of every profile a finger draws in the curve
/// window, its ring opens there and is drawn over everything, and one of its
/// actions changes the curve that is on show.
#[test]
fn fingers_and_their_ring_work_in_the_curve_window_everywhere() -> Result<()> {
    use curves::{Key, Part};
    let line = commands::index("board.turn");
    for profile in PROFILES {
        let mut a = wide(4)?;
        shared::mover(&mut a, 0)?;
        a.windows_start(TWO.to_vec());
        a.windows_use(profile)?;
        side_by_side(&mut a);
        a.prefs.set.fingers = settings::Fingers::On;
        seen(&mut a);
        let mut ms = 0;
        for w in 0..a.window_ids().len() {
            for pane in 0..a.windows.list[w].panes.len() {
                let what = format!("{profile}, window {w}, pane {pane}");
                shared::curve(&mut a, w, pane, 0).with_context(|| what.clone())?;
                let w = a.windows.focus;
                enter(&mut a, w);
                let shown = |a: &Studio| a.curves_shown().unwrap().0;
                let was = shown(&a);
                let canvas = part(&mut a, w, Action::Curves(Part::Canvas)).context(what.clone())?;
                let frame = curves::Frame::of(canvas, was.low());
                let p = was.points[0];
                let (from, to) = (frame.spot(p.at, p.level), frame.spot(p.at, 0.3));
                ms += 3000;
                fingers::slide(&mut a, ms, 20, &[(from, to)])?;
                seen(&mut a);
                let level = shown(&a).points[0].level;
                assert!((level - 0.3).abs() < 0.13, "{what}: {level}");
                // The ring of the curve window, and what is in it.
                let before = shown(&a);
                ms += 3000;
                rest(&mut a, ms, frame.spot(p.at, level))?;
                seen(&mut a);
                assert_eq!(a.ring().map(|r| r.under), Some(Under::Drawn), "{what}");
                assert_eq!(shown(&a), before, "resting changes nothing: {what}");
                let n = (0..8)
                    .find(|n| a.ring_command(Under::Drawn, *n) == line)
                    .unwrap();
                let hit = part(&mut a, w, Action::Touch(Touched::Ring(n as u8)));
                let hit = hit.with_context(|| format!("no ring in {what}"))?;
                ms += 3000;
                fingers::tap(&mut a, ms, middle(hit))?;
                seen(&mut a);
                assert!(a.ring().is_none() && shown(&a) != before, "{what}");
                a.curves_key(Key::Close)?;
            }
        }
    }
    Ok(())
}

/// The keys that a finger does not have are on the screen in every layout: in a
/// strip, or in the row of keys that the layout for fingers has.
#[test]
fn modifier_keys_and_the_ring_are_drawn_in_every_layout() -> Result<()> {
    use crate::studio::touch::held::Mod;
    for profile in PROFILES {
        let mut a = wide(4)?;
        a.windows_start(TWO.to_vec());
        a.windows_use(profile)?;
        side_by_side(&mut a);
        a.prefs.set.fingers = settings::Fingers::On;
        seen(&mut a);
        for w in 0..a.window_ids().len() {
            enter(&mut a, w);
            seen(&mut a);
            for m in [Mod::Shift, Mod::Ctrl, Mod::Alt, Mod::Free] {
                let there = a.window_hits(w);
                let on = there
                    .iter()
                    .filter(|h| h.action == Action::Touch(Touched::Mod(m)));
                assert_eq!(on.count(), 1, "{profile}, window {w}: {m:?}");
            }
            a.perform(commands::index("touch.ring"))?;
            seen(&mut a);
            let ring = |a: &mut Studio, w| {
                let all = a.window_hits(w);
                all.iter()
                    .filter(|h| matches!(h.action, Action::Touch(Touched::Ring(_))))
                    .count()
            };
            assert_eq!(ring(&mut a, w), 9, "{profile}, window {w}");
            for other in (0..a.window_ids().len()).filter(|o| *o != w) {
                assert_eq!(ring(&mut a, other), 0, "{profile}, window {other}");
            }
            a.perform(commands::index("touch.ring"))?;
            assert!(a.ring().is_none());
        }
    }
    Ok(())
}

/// A page alone in its pane begins at the top of it, with small rows and with
/// large ones. The touch layout has keys for its pages, so nothing shows there
/// of the row of tabs that a page has elsewhere.
#[test]
fn a_page_begins_at_the_top_of_its_pane_for_fingers_too() -> Result<()> {
    let tabs = |a: &mut Studio, w: usize| -> Vec<Hit> {
        let mut all = a.window_hits(w);
        // One line belongs to the row of tabs and to what is below it.
        all.retain(|h| matches!(h.action, Action::Tab(_)) && h.h > 1.1);
        all
    };
    for fingers in [settings::Fingers::Off, settings::Fingers::On] {
        let mut a = wide(4)?;
        two(&mut a)?;
        a.prefs.set.fingers = fingers;
        for _ in 0..2 {
            seen(&mut a);
        }
        let top = a.windows.list[1].panes[0].rect.y;
        let first = tabs(&mut a, 1).iter().map(|h| h.y).fold(f32::MAX, f32::min);
        assert!(
            (0. ..5.).contains(&(first - top)),
            "{fingers:?}: {first}, {top}"
        );
        a.windows_use("tablet")?;
        a.action(Action::Tab(Tab::Devices))?;
        for _ in 0..2 {
            seen(&mut a);
        }
        assert!(a.window_hits(0).len() > 30);
        assert_eq!(tabs(&mut a, 0).len(), 0, "{fingers:?}");
    }
    Ok(())
}
