// SPDX-License-Identifier: GPL-3.0-or-later
//! Several windows and display profiles, used as a person uses them: each
//! window is drawn on a CPU surface and gets its own pointer and keys.
use super::*;
use crate::{bridge::Spot, studio::shell_tests::*};
use displays::{fit, Screen};
use keymap::Chord;
use sdl2::keyboard::Scancode;
use skia_safe::{surfaces, Bitmap};

#[path = "windows_line_tests.rs"]
mod line;
#[path = "windows_shared_tests.rs"]
mod shared;
#[path = "windows_small_tests.rs"]
mod small;
#[path = "windows_told_tests.rs"]
mod told;
#[path = "windows_seen_tests.rs"]
mod seen;
#[path = "windows_drags_tests.rs"]
mod drags;
#[path = "windows_choices_tests.rs"]
mod choosing;
#[path = "windows_sharp_tests.rs"]
mod sharp;
#[path = "pins_windows_tests.rs"]
mod pinned;
#[path = "stemview/windows_tests.rs"]
mod stems;
#[path = "windows_steps_tests.rs"]
mod steps;

const PROFILES: [&str; 7] = [
    "",
    "small",
    "tablet",
    "dual-mixer",
    "dual-edit",
    "dual-studio",
    "triple",
];
const TWO: [Screen; 2] = [
    Screen {
        x: 0,
        y: 0,
        w: 1440,
        h: 900,
    },
    Screen {
        x: 1440,
        y: 0,
        w: 1280,
        h: 800,
    },
];

/// Draw a window the way the main loop does.
fn draw(a: &mut Studio, id: u32, (w, h): (u32, u32)) -> Bitmap {
    let mut surface = surfaces::raster_n32_premul((w as i32, h as i32)).unwrap();
    a.window_paint(
        id,
        surface.canvas(),
        &fonts(),
        (1., 1.),
        (w as f32, h as f32),
    );
    let mut out = Bitmap::new();
    out.alloc_pixels_flags(&surface.image_info());
    assert!(surface.read_pixels_to_bitmap(&out, (0, 0)));
    out
}
fn all(a: &mut Studio, size: (u32, u32)) {
    a.tick().unwrap();
    for id in a.window_ids() {
        draw(a, id, size);
    }
}
fn seen(a: &mut Studio) {
    all(a, SIZES[0]);
}
/// Middle of what does this in window `w`.
fn spot(a: &mut Studio, w: usize, action: Action) -> (f32, f32) {
    let hits = a.window_hits(w);
    let hit = hits.iter().rfind(|h| h.action == action);
    middle(*hit.unwrap_or_else(|| panic!("nothing in window {w} does {action:?}")))
}
fn tap(a: &mut Studio, w: usize, action: Action) -> Result<()> {
    seen(a);
    let (x, y) = spot(a, w, action);
    a.window_enter(a.window_ids()[w]);
    a.window_press(x, y)?;
    a.window_release()
}
fn press(a: &mut Studio, w: usize, k: &str) -> Result<()> {
    a.window_enter(a.window_ids()[w]);
    a.window_key(Chord::parse(k).expect("a key"), false)
}
fn run(a: &mut Studio, id: &str) -> Result<()> {
    let done = a.perform(commands::index(id));
    a.windows_settle();
    done
}
fn titles(a: &Studio) -> Vec<String> {
    a.window_ids().iter().map(|id| a.window_name(*id)).collect()
}
/// Windows side by side, as a desktop would have put them.
fn side_by_side(a: &mut Studio) {
    for (n, id) in a.window_ids().into_iter().enumerate() {
        let _ = a.window_go(id);
        let x = n as i32 * 1500;
        a.window_placed(
            id,
            Place {
                x,
                y: 0,
                w: 1440,
                h: 900,
                ..Place::default()
            },
        );
    }
}
fn with_windows(n: usize) -> Result<Studio> {
    let mut a = wide(12)?;
    a.windows_start(TWO.to_vec());
    seen(&mut a);
    a.window_open(n)?;
    side_by_side(&mut a);
    seen(&mut a);
    Ok(a)
}
fn bytes(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.tcs");
    a.now.session.save(&file, false).unwrap();
    std::fs::read(file).unwrap()
}

#[test]
fn opening_sending_swapping_and_closing_keep_one_state() -> Result<()> {
    let mut a = wide(12)?;
    a.windows_start(TWO.to_vec());
    seen(&mut a);
    let before = bytes(&a);
    assert_eq!(titles(&a), ["Arrangement, Devices"]);
    assert!(press(&mut a, 0, "Ctrl+Alt+Shift+/").is_err());

    // The second window comes with what is not on show yet.
    press(&mut a, 0, "Ctrl+Alt+Shift+2")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Devices", "Mixer, Grid"]);
    assert_eq!(a.window_focus(), a.window_ids()[1]);
    assert_eq!(a.window_raise(), Some(a.window_ids()[1]));
    let place = a.window_go(a.window_ids()[1]).unwrap();
    assert_eq!((place.x, place.w, place.maximised), (1440, 1280, true));
    assert!(press(&mut a, 0, "Ctrl+Alt+Shift+2").is_err());

    // What is selected and undone in one is so in the other.
    press(&mut a, 0, "Ctrl+Alt+Shift+,")?;
    let steps = a.undo.len();
    a.window_enter(a.window_ids()[0]);
    a.now.track = 5;
    tap(&mut a, 1, Mute(5))?;
    assert!(a.now.session.tracks[5].lane.mute);
    assert_eq!(a.undo.len(), steps + 1);
    press(&mut a, 0, "Ctrl+Z")?;
    assert!(!a.now.session.tracks[5].lane.mute);
    assert_eq!(bytes(&a), before);

    // The devices go over there, and the arrangement has its window.
    a.window_pane(0, 0);
    a.action(Tab(Tab::Devices))?;
    press(&mut a, 0, "Ctrl+Alt+Shift+.")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement", "Mixer, Grid, Devices"]);
    assert_eq!(a.window_focus(), a.window_ids()[1]);
    press(&mut a, 1, "Ctrl+Alt+Shift+/")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Mixer, Grid, Devices", "Arrangement"]);
    assert_eq!(a.window_focus(), a.window_ids()[0]);
    press(&mut a, 0, "Ctrl+Alt+Shift+/")?;

    // And back below it.
    press(&mut a, 1, "Ctrl+Alt+Shift+1")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Devices", "Mixer, Grid"]);

    // Everything is in the main window once the others are closed.
    press(&mut a, 0, "Ctrl+Alt+Shift+3")?;
    seen(&mut a);
    assert_eq!(a.window_ids().len(), 3);
    assert!(a.window_close(a.window_ids()[0]).is_err());
    assert!(press(&mut a, 0, "Ctrl+Alt+Shift+0").is_err());
    press(&mut a, 2, "Ctrl+Alt+Shift+0")?;
    press(&mut a, 1, "Ctrl+Alt+Shift+0")?;
    seen(&mut a);
    assert_eq!(a.window_ids().len(), 1);
    assert!(!a.finished());
    assert_eq!(bytes(&a), before);
    Ok(())
}

/// The last panel of a window may leave, and the main window is never empty.
#[test]
fn windows_without_panels_close_and_the_main_one_never_is_empty() -> Result<()> {
    let mut a = with_windows(2)?;
    a.window_pane(1, 0);
    press(&mut a, 1, "Ctrl+Alt+Shift+1")?;
    seen(&mut a);
    a.window_pane(1, 0);
    press(&mut a, 1, "Ctrl+Alt+Shift+1")?;
    seen(&mut a);
    assert_eq!(a.window_ids().len(), 1, "{:?}", titles(&a));

    let mut a = wide(3)?;
    seen(&mut a);
    // The third window comes after the second.
    let why = a.window_send(Some(2)).unwrap_err();
    assert_eq!(why.to_string(), "Open the second window first");
    for _ in 0..4 {
        seen(&mut a);
        a.window_enter(a.window_ids()[0]);
        run(&mut a, "window.send-2")?;
        seen(&mut a);
    }
    assert!(!titles(&a)[0].is_empty());
    Ok(())
}

/// Every page there is can go to another window, with nothing done for it.
#[test]
fn every_page_can_be_sent_and_drawn_in_another_window() -> Result<()> {
    let tabs = [Tab::Devices, Tab::Mixer, Tab::Notes];
    let pages = (0..PAGES.len()).map(Tab::Tools);
    for tab in tabs.into_iter().chain(pages) {
        let mut a = wide(3)?;
        seen(&mut a);
        a.action(Tab(tab))?;
        a.windows_settle();
        seen(&mut a);
        a.arrange.focus = false;
        press(&mut a, 0, "Ctrl+Alt+Shift+.")?;
        side_by_side(&mut a);
        seen(&mut a);
        assert_eq!(titles(&a)[0], "Arrangement", "{tab:?}");
        assert_eq!(a.window_seat(), (1, 0), "{tab:?}");
        assert!(a.window_hits(1).len() > 8, "{tab:?}");
        // Its keys work there, and the arrangement keeps its own.
        for k in ["Tab", "Right", "Down", "Shift+Tab"] {
            let _ = press(&mut a, 1, k);
        }
        seen(&mut a);
        let name = titles(&a)[1].clone();
        press(&mut a, 1, "Ctrl+Alt+Shift+0")?;
        seen(&mut a);
        assert_eq!(titles(&a), [format!("Arrangement, {name}")], "{tab:?}");
    }
    Ok(())
}

#[test]
fn the_same_panel_in_two_windows_stays_in_step() -> Result<()> {
    let mut a = with_windows(2)?;
    // The arrangement in both, and the mixer below the first.
    a.window_pane(1, 0);
    a.layout_show(layout::Kind::Arrange)?;
    a.windows_settle();
    seen(&mut a);
    assert!(titles(&a)[1].starts_with("Arrangement"), "{:?}", titles(&a));
    a.window_enter(a.window_ids()[0]);
    a.action(Tab(Tab::Mixer))?;
    seen(&mut a);
    let looks = |a: &mut Studio| {
        a.tick().unwrap();
        let ids = a.window_ids();
        let one = draw(a, ids[0], SIZES[0]);
        let two = draw(a, ids[1], SIZES[0]);
        [one, two].map(|b| b.peek_pixels().unwrap().bytes().unwrap().to_vec())
    };
    let clips = |a: &mut Studio, w: usize| {
        let hits = a.window_hits(w);
        let mut all: Vec<_> = hits.iter().map(|h| h.action).collect();
        all.retain(|a| matches!(a, Clip(1, _)));
        all.dedup();
        all.len()
    };
    let before = looks(&mut a);
    let n = clips(&mut a, 0);
    assert!(n > 2 && clips(&mut a, 1) == n);
    tap(&mut a, 1, Clip(1, 2))?;
    press(&mut a, 1, "Delete")?;
    let after = looks(&mut a);
    assert_eq!((clips(&mut a, 0), clips(&mut a, 1)), (n - 1, n - 1));
    assert!(before[0] != after[0] && before[1] != after[1]);
    // Undone in the other one, and both are back.
    press(&mut a, 0, "Ctrl+Z")?;
    looks(&mut a);
    assert_eq!((clips(&mut a, 0), clips(&mut a, 1)), (n, n));
    // Each scrolls for itself.
    let first = a.first;
    let (id, over) = (a.window_ids()[1], spot(&mut a, 1, Select(0)));
    a.window_wheel(id, over, (0., -3.))?;
    seen(&mut a);
    assert_eq!(a.first, first);
    let hits = a.window_hits(1);
    assert!(!hits.iter().any(|h| h.action == Select(0)));
    assert!(a.window_hits(0).iter().any(|h| h.action == Select(0)));
    Ok(())
}

/// Panels are inside their window and beside each other, at every size that a
/// profile is meant for, and what can be pointed at is in its panel.
#[test]
fn every_profile_lays_out_without_overlap() -> Result<()> {
    for id in PROFILES {
        let mut a = wide(12)?;
        a.windows_start(TWO.to_vec());
        a.windows_use(id)?;
        let mut sizes = vec![(1440, 900), (1160, 740), (1920, 1080)];
        if matches!(id, "small" | "tablet") {
            sizes.push((990, 560));
        }
        for size in sizes {
            all(&mut a, size);
            all(&mut a, size);
            let (w, h) = (size.0 as f32, size.1 as f32);
            for (k, win) in a.window_ids().into_iter().enumerate() {
                let what = format!("{id:?} window {k} at {size:?}");
                let rects = a.window_rects(k);
                if rects.len() > 1 || id == "tablet" {
                    for r in &rects {
                        assert!(r.y >= 0. && r.y + r.h <= h, "{what}: {r:?}");
                    }
                    for p in rects.windows(2) {
                        assert!(p[0].y + p[0].h <= p[1].y, "{what}: {p:?}");
                    }
                    // The one with the keys always has room.
                    let own = a.windows.list[k].pane;
                    assert!(!rects[own].folded && rects[own].h >= 200., "{what}");
                }
                for hit in a.window_hits(k) {
                    let inside = hit.x >= -4. && hit.x + hit.w <= w + 4.;
                    let below = hit.y >= -8. && hit.y + hit.h <= h + 4.;
                    assert!(inside && below, "{what}: {hit:?}");
                }
                assert!(!a.window_name(win).is_empty());
            }
            assert_eq!(a.window_ids().len(), wanted(id), "{id}");
        }
    }
    Ok(())
}
fn wanted(id: &str) -> usize {
    match id {
        "triple" => 3,
        id if id.starts_with("dual") => 2,
        _ => 1,
    }
}

/// One panel at a time fills a small window, and the usual keys change it.
#[test]
fn the_small_profile_shows_one_page_in_all_of_the_window() -> Result<()> {
    let mut a = wide(12)?;
    a.windows_use("small")?;
    let size = (990, 560);
    all(&mut a, size);
    assert_eq!(titles(&a), ["Arrangement"]);
    assert_eq!(a.window_least(), Some((990., 560.)));
    let steps = [
        ("view.mix", "Mixer"),
        ("view.arrange", "Arrangement"),
        ("go.notes", "Notes"),
        ("go.devices", "Devices"),
        ("view.arrange", "Arrangement"),
        ("go.settings", "Settings"),
    ];
    for (id, name) in steps {
        run(&mut a, id)?;
        all(&mut a, size);
        assert_eq!(titles(&a), [name], "{id}");
    }
    // To the arrangement and back with the key that changes the focus.
    press(&mut a, 0, "`")?;
    assert_eq!(titles(&a), ["Arrangement"]);
    press(&mut a, 0, "`")?;
    assert_eq!(titles(&a), ["Settings"]);
    // The usual window is as it was.
    a.windows_use("")?;
    seen(&mut a);
    assert!(a.windows.plain());
    Ok(())
}

#[test]
fn the_tablet_profile_has_room_for_fingers_and_needs_no_right_click() -> Result<()> {
    let mut a = wide(12)?;
    a.windows_use("tablet")?;
    for size in [(1160, 740), (1280, 800), (990, 560)] {
        all(&mut a, size);
        let bars = a.windows.list[0].over.clone();
        assert!(bars.len() > 30);
        for h in &bars {
            assert!(h.w >= TOUCH && h.h >= TOUCH, "{size:?}: {h:?}");
        }
        for (n, one) in bars.iter().enumerate() {
            for two in &bars[..n] {
                let apart = one.x >= two.x + two.w
                    || two.x >= one.x + one.w
                    || one.y >= two.y + two.h
                    || two.y >= one.y + one.h;
                assert!(apart, "{one:?} is over {two:?}");
            }
        }
    }
    let size = (1160, 740);
    let touch = |a: &mut Studio, action: Action| -> Result<()> {
        all(a, size);
        let (x, y) = spot(a, 0, action);
        a.window_press(x, y)?;
        a.window_release()
    };
    // Every page is a touch away.
    for (n, (name, _)) in a.touch_pages().into_iter().enumerate() {
        touch(&mut a, Action::Window(Part::Page(n as u8)))?;
        all(&mut a, size);
        assert!(a.touch_pages()[n].1, "{name}");
    }
    touch(&mut a, Action::Window(Part::Page(0)))?;
    // A finger beside a small button still finds it.
    all(&mut a, size);
    let mute = a
        .window_hits(0)
        .into_iter()
        .find(|h| h.action == Mute(2))
        .unwrap();
    a.window_press(mute.x + mute.w / 2., mute.y - 3.)?;
    a.window_release()?;
    assert!(a.now.session.tracks[2].lane.mute);
    // Keys on the screen, with and without a modifier.
    all(&mut a, size);
    let head = a.window_hits(0);
    let head = head.iter().find(|h| h.action == Select(2)).unwrap();
    a.window_press(head.x + 24., head.y + 12.)?;
    a.window_release()?;
    assert_eq!(a.now.track, 2);
    let down = PADS.iter().position(|p| p.0 == "Down").unwrap() as u8;
    touch(&mut a, Action::Window(Part::Key(down)))?;
    assert_eq!(a.now.track, 3);
    touch(&mut a, Action::Window(Part::Latch(1)))?;
    assert_eq!(a.latched(), [false, true, false]);
    touch(&mut a, Action::Window(Part::Key(down)))?;
    assert_eq!(a.latched(), [false; 3]);
    // The next touch is a right click, once.
    touch(&mut a, Action::Window(Part::Latch(0)))?;
    assert!(a.latched()[0]);
    touch(&mut a, Clip(2, 0))?;
    assert!(!a.latched()[0]);
    // Lists are larger, and are used where they are drawn.
    touch(
        &mut a,
        Action::Command(commands::index("display.choose") as u16),
    )?;
    all(&mut a, size);
    assert!(a.overlay());
    // The keys on the screen go on with them.
    let esc = PADS.iter().position(|p| p.0 == "Esc").unwrap() as u8;
    touch(&mut a, Action::Window(Part::Key(down)))?;
    assert!(a.overlay());
    touch(&mut a, Action::Window(Part::Key(esc)))?;
    assert!(!a.overlay());
    touch(
        &mut a,
        Action::Command(commands::index("display.choose") as u16),
    )?;
    all(&mut a, size);
    let rows = a.windows.list[0].over.clone();
    let row = rows
        .iter()
        .find(|h| matches!(h.action, Overlay(Spot::Row(0))));
    let row = *row.expect("the first profile");
    assert!(row.h >= TOUCH - 1., "{row:?}");
    let (x, y) = middle(row);
    a.window_press(x, y)?;
    a.window_release()?;
    all(&mut a, size);
    assert_eq!(a.profile_name(), "Single display, large");
    Ok(())
}

#[test]
fn windows_come_back_and_stay_on_a_display() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let fresh = |screens: &[Screen]| -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        a.windows_start(screens.to_vec());
        seen(&mut a);
        Ok(a)
    };
    let mut a = fresh(&TWO)?;
    a.windows_use("dual-mixer")?;
    let ids = a.window_ids();
    let one = Place {
        x: 40,
        y: 30,
        w: 1200,
        h: 800,
        ..Place::default()
    };
    let two = Place {
        x: 1500,
        y: 20,
        w: 1180,
        h: 760,
        display: 1,
        full: true,
        ..one
    };
    a.window_placed(ids[0], one);
    a.window_placed(ids[1], two);
    // The page beside the mixer is another one now.
    a.window_pane(1, 1);
    a.action(Tab(Tab::Notes))?;
    a.windows_settle();
    a.windows_keep();

    let mut a = fresh(&TWO)?;
    assert_eq!(a.profile_name(), "Dual display, arranger and mixer");
    assert_eq!(titles(&a), ["Arrangement, Devices", "Mixer, Notes"]);
    let ids = a.window_ids();
    assert_eq!(a.window_go(ids[0]), Some(one));
    assert_eq!(a.window_go(ids[1]), Some(two));
    assert_eq!(a.window_go(ids[1]), None);

    // The second display is gone, and the first is smaller.
    let less = [Screen {
        x: 0,
        y: 0,
        w: 1100,
        h: 700,
    }];
    let mut a = fresh(&less)?;
    assert_eq!(a.window_ids().len(), 2);
    for id in a.window_ids() {
        let p = a.window_go(id).unwrap();
        assert!(p.x >= 0 && p.y >= 0 && p.x + p.w as i32 <= 1100 && p.y + p.h as i32 <= 700);
    }
    // It goes while the program runs.
    let mut a = fresh(&TWO)?;
    for id in a.window_ids() {
        assert!(a.window_go(id).is_some());
    }
    a.windows_screens(TWO[..1].to_vec());
    let p = a.window_go(a.window_ids()[1]).unwrap();
    assert!(p.x + p.w as i32 <= 1440 && p.display == 0, "{p:?}");
    assert_eq!(a.window_go(a.window_ids()[0]), None);

    // Or its panels fold into the main window, until it is there again.
    let mut a = fresh(&TWO)?;
    a.display_fold();
    assert_eq!(a.window_ids().len(), 2);
    a.windows_screens(TWO[..1].to_vec());
    seen(&mut a);
    assert_eq!(a.window_ids().len(), 1);
    a.windows_screens(TWO.to_vec());
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Devices", "Mixer, Notes"]);
    assert_eq!(a.window_go(a.window_ids()[1]), Some(two));
    Ok(())
}
#[test]
fn a_place_is_moved_no_more_than_it_must() {
    let p = Place {
        x: 1500,
        y: 100,
        w: 900,
        h: 600,
        display: 1,
        ..Place::default()
    };
    assert_eq!(fit(p, &TWO), p);
    assert_eq!(fit(p, &[]), p);
    let over = Place { x: 2300, ..p };
    assert_eq!(fit(over, &TWO).x, 1440 + 1280 - 900);
    let away = Place {
        x: -4000,
        y: -4000,
        w: 9000,
        h: 9000,
        display: 0,
        ..p
    };
    let back = fit(away, &TWO);
    assert_eq!((back.x, back.y, back.w, back.h), (0, 0, 1440, 900));
    // Displays may lie to the left of the first.
    let left = [Screen { x: 0, ..TWO[0] }, Screen { x: -1280, ..TWO[1] }];
    let p = Place { x: -900, ..p };
    assert_eq!(fit(p, &left).display, 1);
}

#[test]
fn own_arrangements_have_names_and_settings_forgive_what_is_wrong() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let mut a = wide(4)?;
    a.load_settings(Some(file.clone()));
    a.windows_start(TWO.to_vec());
    seen(&mut a);
    assert!(run(&mut a, "display.rename").is_err());
    a.window_open(2)?;
    seen(&mut a);
    assert_eq!(a.profile_name(), "Own arrangement");
    press(&mut a, 1, "Ctrl+Alt+Shift+8")?;
    a.type_text("Tracking")?;
    press(&mut a, 1, "Enter")?;
    assert_eq!(a.profile_name(), "Tracking");
    let kept = titles(&a);
    a.windows_use("triple")?;
    seen(&mut a);
    assert_eq!(a.window_ids().len(), 3);
    a.windows_use("=Tracking")?;
    seen(&mut a);
    assert_eq!(titles(&a), kept);
    run(&mut a, "display.rename")?;
    a.type_text("Triple display")?;
    assert!(press(&mut a, 0, "Enter").is_err(), "the name is taken");
    for _ in 0..14 {
        press(&mut a, 0, "Backspace")?;
    }
    a.type_text("Room two")?;
    press(&mut a, 0, "Enter")?;
    assert_eq!(a.profile_name(), "Room two");
    let mut b = wide(4)?;
    b.load_settings(Some(file.clone()));
    b.windows_start(TWO.to_vec());
    seen(&mut b);
    assert_eq!((b.profile_name(), titles(&b)), ("Room two".into(), kept));
    run(&mut b, "display.delete")?;
    seen(&mut b);
    assert!(b.windows.plain());
    assert!(!std::fs::read_to_string(&file)?.contains("Room two"));

    // A built-in one can be changed and put back.
    b.windows_use("dual-edit")?;
    b.window_pane(1, 1);
    b.window_send(Some(0))?;
    seen(&mut b);
    assert_eq!(titles(&b), ["Arrangement, Devices", "Notes"]);
    b.windows_use("")?;
    b.windows_use("dual-edit")?;
    assert_eq!(titles(&b), ["Arrangement, Devices", "Notes"]);
    run(&mut b, "display.reset")?;
    assert_eq!(titles(&b), ["Arrangement", "Notes, Devices"]);
    Ok(())
}

#[test]
fn keys_go_to_the_window_that_has_them() -> Result<()> {
    let mut a = with_windows(3)?;
    // The palette opens where it was asked for, and only there.
    press(&mut a, 1, "Ctrl+K").or_else(|_| run(&mut a, "help.palette"))?;
    seen(&mut a);
    let lists = |a: &mut Studio| -> Vec<bool> {
        let has = |h: &Hit| matches!(h.action, Overlay(_));
        (0..3).map(|w| a.window_hits(w).iter().any(has)).collect()
    };
    assert_eq!(lists(&mut a), [false, true, false]);
    a.window_enter(a.window_ids()[0]);
    assert!(!a.overlay() && !a.typing());
    seen(&mut a);
    assert_eq!(lists(&mut a), [false, true, false]);
    // Transport and undo work in the other two meanwhile.
    for w in [0, 2] {
        press(&mut a, w, "L")?;
    }
    a.window_enter(a.window_ids()[1]);
    assert!(a.overlay());
    a.type_text("triple")?;
    press(&mut a, 1, "Esc")?;
    if a.overlay() {
        press(&mut a, 1, "Esc")?;
    }
    assert!(!a.overlay());

    // Two text fields at once, each with its own text.
    a.window_enter(a.window_ids()[0]);
    a.now.track = 1;
    a.rename_row()?;
    a.windows_settle();
    a.type_text("First")?;
    a.window_enter(a.window_ids()[1]);
    assert!(!a.typing());
    a.now.track = 6;
    a.window_enter(a.window_ids()[0]);
    assert!(a.typing());
    // It is for the track that was selected when it was begun.
    press(&mut a, 0, "Enter")?;
    assert_eq!(a.now.session.tracks[1].lane.name, "First");
    assert_eq!(a.now.session.tracks[6].lane.name, "Track 7");

    // Letters are a piano in every window, also with the same key held.
    press(&mut a, 0, "Ctrl+Alt+P")?;
    for w in 0..3 {
        a.window_enter(a.window_ids()[w]);
        assert!(a.playing.on);
        assert!(a.piano_key(Some(Scancode::A), true, false, false), "{w}");
        a.piano_key(Some(Scancode::A), false, false, false);
    }
    assert_eq!(a.playing.drain().count(), 6);
    // Each window goes on to the next, and around.
    for w in [0, 1, 2] {
        press(&mut a, w, "Ctrl+Alt+Shift+,")?;
        assert_eq!(a.window_focus(), a.window_ids()[(w + 1) % 3]);
    }
    // Within a window the key for the focus goes through its panels.
    let start = a.window_seat();
    assert_eq!(start.0, 0);
    a.window_pane(1, 0);
    press(&mut a, 1, "`")?;
    assert_eq!(a.window_seat(), (1, 1));
    press(&mut a, 1, "`")?;
    assert_eq!(a.window_seat(), (1, 0));
    Ok(())
}

/// Where the arrangement has no page below it, a name is typed on a page
/// elsewhere. The keys go there and come back, and nothing stays empty.
#[test]
fn a_name_is_typed_in_every_profile_and_the_keys_come_back() -> Result<()> {
    for id in PROFILES {
        for (kind, accept) in [
            (layout::Kind::Arrange, true),
            (layout::Kind::Arrange, false),
            (layout::Kind::Mix, true),
        ] {
            let mut a = wide(4)?;
            a.windows_start(TWO.to_vec());
            a.windows_use(id)?;
            seen(&mut a);
            a.layout_show(kind)?;
            a.arrange.focus = kind == layout::Kind::Arrange;
            a.windows_settle();
            seen(&mut a);
            let (from, before) = (a.window_seat(), titles(&a));
            let both = a.windows.pane().show == Show::Both;
            a.now.track = 2;
            press(&mut a, from.0, "Ctrl+F2")?;
            seen(&mut a);
            let what = format!("{id:?} {kind:?} {accept}");
            assert!(a.typing(), "{what}");
            a.type_text("Bells")?;
            let w = a.window_seat().0;
            press(&mut a, w, if accept { "Enter" } else { "Esc" })?;
            seen(&mut a);
            assert!(!a.typing(), "{what}");
            let name = if accept { "Bells" } else { "Track 3" };
            assert_eq!(a.now.session.tracks[2].lane.name, name, "{what}");
            // A pane for both gives the room of the mixer to the page, as ever.
            if kind == layout::Kind::Arrange || !both {
                assert_eq!((a.window_seat(), titles(&a)), (from, before), "{what}");
            }
            for w in 0..a.windows.list.len() {
                assert!(a.window_hits(w).len() > 8, "{what}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_key_that_was_held_is_let_go_in_another_window() -> Result<()> {
    let mut a = with_windows(2)?;
    a.window_enter(a.window_ids()[0]);
    *a.desk.holds() = Some(sdl2::keyboard::Keycode::Return);
    a.window_enter(a.window_ids()[1]);
    assert!(a.desk.holds().is_none());
    a.window_key_up(Some(sdl2::keyboard::Keycode::Return))?;
    a.window_enter(a.window_ids()[0]);
    assert!(a.desk.holds().is_none());
    Ok(())
}

#[test]
fn clips_are_dragged_from_one_window_to_another() -> Result<()> {
    let mut a = with_windows(2)?;
    a.window_pane(1, 0);
    a.layout_show(layout::Kind::Arrange)?;
    a.windows_settle();
    side_by_side(&mut a);
    seen(&mut a);
    let ids = a.window_ids();
    let from = spot(&mut a, 0, Clip(1, 2));
    // Over there it is let go on the first track, at the same time.
    let (_, y) = spot(&mut a, 1, Select(0));
    a.window_enter(ids[0]);
    a.window_press(from.0, from.1)?;
    a.window_motion(ids[0], from.0 + 6., from.1);
    // The pointer is held by the first window, so it counts from there.
    a.window_motion(ids[0], 1500. + from.0, y);
    assert_eq!(a.window_focus(), ids[0]);
    a.tick()?;
    seen(&mut a);
    a.window_motion(ids[0], 1500. + from.0, y);
    a.window_release()?;
    let count = |a: &Studio, n: usize| a.now.session.tracks[n].lane.clips.len();
    assert_eq!((count(&a, 1), count(&a, 0)), (7, 9));
    press(&mut a, 1, "Ctrl+Z")?;
    assert_eq!((count(&a, 1), count(&a, 0)), (8, 8));

    // A fader does not follow the pointer into another window.
    a.window_pane(1, 0);
    a.layout_show(layout::Kind::Mix)?;
    a.windows_settle();
    seen(&mut a);
    let volume = Action::Volume(2);
    let (x, y) = spot(&mut a, 1, volume);
    a.window_enter(ids[1]);
    a.window_press(x, y)?;
    a.window_motion(ids[1], x, y - 10.);
    a.window_motion(ids[1], -700., y - 20.);
    assert!(a.windows.away.is_none());
    a.window_release()?;
    assert!(a.drag.is_none());
    Ok(())
}

#[test]
fn files_are_dropped_on_any_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("tone.wav");
    audio::export(&wide(1)?.now.session, &file)?;
    let mut a = with_windows(2)?;
    let n = a.now.session.tracks.len();
    a.window_enter(a.window_ids()[1]);
    a.window_drop(300., 300., &file)?;
    let until = Instant::now() + std::time::Duration::from_secs(20);
    while a.busy() && Instant::now() < until {
        a.tick()?;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    a.tick()?;
    assert!(a.now.session.tracks.len() > n || !a.status.is_empty());
    seen(&mut a);
    Ok(())
}

#[test]
fn closing_a_window_loses_no_text_and_ends_a_drag() -> Result<()> {
    let mut a = with_windows(3)?;
    let ids = a.window_ids();
    a.window_enter(ids[2]);
    a.now.track = 3;
    a.rename_row()?;
    a.windows_settle();
    a.type_text("Half a na")?;
    a.window_close(ids[2])?;
    seen(&mut a);
    // What was typed goes on in the main window.
    assert!(a.typing() && a.window_focus() == ids[0]);
    a.type_text("me")?;
    press(&mut a, 0, "Enter")?;
    assert_eq!(a.now.session.tracks[3].lane.name, "Half a name");

    // The window goes away under a fader that is held.
    let (x, y) = spot(&mut a, 1, Action::Volume(2));
    a.window_enter(ids[1]);
    let steps = a.undo.len();
    a.window_press(x, y)?;
    a.window_motion(ids[1], x, y - 25.);
    a.window_lost(ids[1]);
    a.tick()?;
    assert!(a.status.contains("lost"), "{}", a.status);
    assert!(a.drag.is_none() && a.windows.grab.is_none());
    assert_eq!(a.undo.len(), steps + 1);
    seen(&mut a);
    assert_eq!(a.window_ids(), [ids[0]]);
    // Events that were still on their way find no window and do no harm.
    a.window_motion(ids[1], 5., 5.);
    a.window_enter(ids[1]);
    a.window_wheel(ids[1], (5., 5.), (0., 1.))?;
    a.window_release()?;
    Ok(())
}

#[test]
fn projects_and_profiles_change_while_windows_are_open() -> Result<()> {
    let mut a = with_windows(3)?;
    let shown = titles(&a);
    tap(&mut a, 1, Mute(3))?;
    a.tab_open(wide(2)?)?;
    a.windows_settle();
    seen(&mut a);
    assert_eq!(a.now.session.tracks.len(), 2);
    assert_eq!(titles(&a), shown);
    a.tab_show(0)?;
    seen(&mut a);
    assert_eq!((a.now.session.tracks.len(), titles(&a)), (12, shown));
    for id in PROFILES.iter().chain(PROFILES.iter().rev()) {
        a.windows_use(id)?;
        a.tab_show(1)?;
        seen(&mut a);
        a.tab_show(0)?;
        seen(&mut a);
        assert_eq!(a.window_ids().len(), wanted(id));
    }
    assert!(a.windows.plain());
    // From the settings page, which stays while it is used.
    run(&mut a, "go.settings")?;
    for _ in 0..9 {
        seen(&mut a);
        run(&mut a, "display.next")?;
        seen(&mut a);
        assert!(titles(&a).concat().contains("Settings"), "{:?}", titles(&a));
    }
    Ok(())
}

/// Windows that cannot be seen cost nothing, not even the readers of taps.
#[test]
fn hidden_windows_are_left_alone() -> Result<()> {
    let mut a = with_windows(3)?;
    let ids = a.window_ids();
    assert_eq!(a.windows.others().count(), 4);
    a.window_hidden(ids[1], true);
    a.window_hidden(ids[2], true);
    a.window_enter(ids[0]);
    assert_eq!(a.windows.others().count(), 0);
    a.tick()?;
    Ok(())
}

/// The project does not know how many windows showed it.
#[test]
fn windows_are_not_part_of_a_project() -> Result<()> {
    let mut a = wide(3)?;
    let before = bytes(&a);
    for id in PROFILES {
        a.windows_use(id)?;
        seen(&mut a);
        assert!(!a.dirty() && a.undo.is_empty(), "{id}");
        assert_eq!(bytes(&a), before, "{id}");
    }
    Ok(())
}

#[test]
fn plug_in_windows_open_beside_the_window_that_asked() -> Result<()> {
    let mut a = wide(2)?;
    a.windows_start(TWO[..1].to_vec());
    assert_eq!(a.window_corner(Some((7, 9))), Some((7, 9)));
    assert_eq!(a.window_corner(None), None);
    let mut a = with_windows(2)?;
    a.window_enter(a.window_ids()[1]);
    assert_eq!(a.window_corner(None), Some((1560, 60)));
    // A place of before counts where it can still be seen.
    assert_eq!(a.window_corner(Some((90, 80))), Some((90, 80)));
    assert_eq!(a.window_corner(Some((9000, 80))), Some((1560, 60)));
    Ok(())
}

#[test]
fn three_windows_on_hundreds_of_tracks_stay_quick() -> Result<()> {
    let mut a = wide(256)?;
    a.windows_start(TWO.to_vec());
    a.windows_use("triple")?;
    all(&mut a, (1920, 1080));
    let fonts = fonts();
    let mut least = f64::MAX;
    for _ in 0..12 {
        let t = crate::audio::pace::Watch::start();
        a.tick()?;
        for id in a.window_ids() {
            let mut recorder = skia_safe::PictureRecorder::new();
            let canvas = recorder.begin_recording(skia_safe::Rect::from_wh(1920., 1080.), false);
            a.window_paint(id, canvas, &fonts, (1., 1.), (1920., 1080.));
        }
        least = least.min(t.elapsed().as_secs_f64() * 1000.);
    }
    println!("three windows: {least:.1} ms of commands");
    let limit = if cfg!(debug_assertions) { 300. } else { 16. };
    assert!(least < limit, "{least:.1} ms");
    Ok(())
}
