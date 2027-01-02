// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings page, its file, and what each setting changes.
use super::*;
use crate::{paint::audit, studio::shell_tests::*};

fn row(a: &Studio, label: &str) -> usize {
    let at = a.panel.tools.iter().position(|t| t.label == label);
    at.unwrap_or_else(|| panic!("no {label}"))
}
fn value(a: &mut Studio, label: &str) -> String {
    see(a);
    a.panel.tools[row(a, label)].value.clone()
}

#[test]
fn every_setting_is_reached_by_keyboard_kept_and_applied_at_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("trackcraft/settings.json");
    // The language of the help can only be turned where there is another one.
    let other = dir.path().join("trackcraft/languages/Another");
    std::fs::create_dir_all(&other)?;
    std::fs::write(
        other.join("words.txt"),
        "area: Words\n\n# words\n= close: Shut\n",
    )?;
    let mut a = Studio::new(None)?;
    a.load_settings(Some(file.clone()));
    keys(&mut a, "Ctrl+F12")?;
    see(&mut a);
    assert_eq!(a.sheet(), Some(controls::Sheet::Settings));
    commands::tests::documented(&a);
    // Tab reaches every control, Enter and Shift+Enter turn it both ways.
    let n = a.panel.tools.len();
    for k in 0..n {
        see(&mut a);
        keys(&mut a, "Tab")?;
        assert_eq!(a.panel.focus, Some(k));
        let label = a.panel.tools[k].label.clone();
        let elsewhere = [
            "Back to session",
            "Snapshots",
            "Shortcuts",
            "Open last projects",
            "Computer keys",
            "Piano panel",
            "Audio device",
            "Monitors",
            "Controllers",
            "Network control",
            "Display system",
            "Manual",
            "Tour",
            // This only tells something.
            "Listening",
            // These ask for text or need some first. See the browser's tests.
            "Project folders",
            "Library folder",
            "New files",
            "Other folders",
            "Creator",
            "Sync",
            "Touch, pen",
        ];
        if elsewhere.contains(&label.as_str()) {
            continue;
        }
        let was = value(&mut a, &label);
        keys(&mut a, "Enter")?;
        go_on(&mut a)?;
        let next = value(&mut a, &label);
        assert_ne!(was, next, "{label}");
        keys(&mut a, "Shift+Enter")?;
        assert_eq!(value(&mut a, &label), was, "{label}");
    }
    assert_eq!(a.prefs.set, Settings::default());
    a.theme_step(1)?;
    a.prefer(|s| (s.scale, s.autosave, s.bars) = (150, 10, 4));
    a.prefer(|s| (s.grid, s.length, s.velocity) = (240, 480, 80));
    a.prefer(|s| (s.rows, s.snap) = (Rows::Large, false));
    see(&mut a);
    let roll = &a.midi.roll;
    assert_eq!((roll.grid, roll.len, roll.velocity), (240, 480, 80));
    assert_eq!((a.fixed_scale(), a.arrange.zoom), (Some(1.5), 1.6));

    // The next start, and every project in it, begins with them.
    let mut b = Studio::new(None)?;
    b.load_settings(Some(file.clone()));
    assert_eq!(b.prefs.set, a.prefs.set);
    assert_eq!(b.look().theme, theme::Theme::Light);
    assert!(!b.snap && b.arrange.zoom == 1.6);
    b.action(Mute(0))?;
    b.action(New)?;
    see(&mut b);
    assert!(!b.snap && b.arrange.zoom == 1.6);
    b.action(Action::Tab(Tab::Tools(3)))?;
    see(&mut b);
    b.action(Tool(0))?;
    see(&mut b);
    let seq = b.now.session.tracks[0].lane.sequence.as_ref().unwrap();
    assert_eq!((seq.bars, b.midi.roll.len), (4, 480));
    // A project that was there keeps its own view when it comes back.
    b.arrange.zoom = 2.;
    b.tab_step(1)?;
    b.tab_step(1)?;
    assert_eq!(b.arrange.zoom, 2.);
    assert_eq!(b.look().theme, theme::Theme::Light);
    Ok(())
}

#[test]
fn the_file_forgives_and_keeps_what_it_does_not_know() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    // Whatever makes sense is taken, one entry at a time.
    std::fs::write(
        &file,
        r#"{"theme":"light","contrast":99,"scale":"big","autosave":5,"future":{"x":[1]}}"#,
    )?;
    let mut a = Studio::new(None)?;
    a.load_settings(Some(file.clone()));
    assert!(a.status.starts_with("2 settings"), "{}", a.status);
    let s = a.prefs.set.clone();
    assert_eq!((s.theme, s.contrast), (theme::Theme::Light, 0));
    assert_eq!((s.scale, s.autosave), (0, 5));
    a.prefer(|s| s.contrast = 1);
    let text = std::fs::read_to_string(&file)?;
    assert!(text.contains("future") && text.contains("\"contrast\": 1"));
    // A file from before any of this, and none at all.
    std::fs::write(&file, "{}")?;
    a.load_settings(Some(file.clone()));
    assert_eq!(a.prefs.set, Settings::default());
    // One that is damaged stays beside the new one.
    std::fs::write(&file, "{broken")?;
    a.load_settings(Some(file.clone()));
    a.prefer(|s| s.contrast = 2);
    let kept = std::fs::read_to_string(file.with_extension("json.bak"))?;
    assert_eq!(kept, "{broken");
    assert!(std::fs::read_to_string(&file)?.contains("\"contrast\": 2"));
    Ok(())
}

#[test]
fn settings_are_found_by_the_palette_and_by_the_first_page() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    for (search, label) in [
        ("interface scale", "Interface scale"),
        ("autosave", "Autosave"),
        ("follow playhead", "Follow playhead"),
        ("double-click clip", "Double-click clip"),
    ] {
        keys(&mut a, "Ctrl+K")?;
        a.type_text(search)?;
        keys(&mut a, "Enter")?;
        see(&mut a);
        assert_eq!(a.sheet(), Some(controls::Sheet::Settings), "{search}");
        assert_eq!(a.panel.focus, Some(row(&a, label)));
        a.action(Action::Tab(Tab::Tools(1)))?;
    }
    keys(&mut a, "F1")?;
    see(&mut a);
    // What was there keeps its place.
    let first: Vec<&str> = a.panel.tools[..20].iter().map(|t| t.group).collect();
    let want = [
        ("Project", 4),
        ("Library", 4),
        ("Audio", 5),
        ("Timeline", 4),
        ("Exchange", 3),
    ];
    let want: Vec<&str> = want.iter().flat_map(|w| vec![w.0; w.1]).collect();
    assert_eq!(first, want);
    let k = row(&a, "Settings");
    click(&mut a, Tool(k))?;
    assert!(a.prefs.page);
    keys(&mut a, "F1")?;
    assert!(!a.prefs.page);
    Ok(())
}

/// All groups are there, each control has room for its name, and none lies on
/// another or out of the page.
#[test]
fn the_page_has_room_for_everything_in_every_window() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.open_settings()?;
    for size in [(1160, 740), (1440, 900), (2560, 1400)] {
        look(&mut a, size);
        let mut groups: Vec<&str> = a.panel.tools.iter().map(|t| t.group).collect();
        groups.dedup();
        let want = ["Look", "Saving", "Library", "Audio", "Playing", "Editing"];
        assert_eq!(
            groups,
            [&want[..], &["Screen reader", "Playing notes", "Help", "Displays"]].concat()
        );
        // Whole names, and values that are not cut.
        audit::begin();
        look(&mut a, size);
        let seen = audit::end();
        for t in &a.panel.tools {
            for text in [t.label.as_str(), t.value.as_str()] {
                // A path may lose its middle, and says both ends then.
                let cut = |s: &str| s.contains('…') && text.ends_with(s.rsplit('…').next().unwrap());
                let path = crate::workspace::is_path(text);
                let same = |s: &str| s == text || path && cut(s);
                let there = text.is_empty() || seen.iter().any(|s| same(&s.0));
                assert!(there, "\"{text}\" is cut at {size:?}");
            }
        }
        let count = a.panel.tools.len();
        let all: Vec<Hit> = (0..count).map(|i| find(&a, Action::Tool(i))).collect();
        for (i, h) in all.iter().enumerate() {
            assert!(h.w >= 150. && h.h >= 18., "{h:?} at {size:?}");
            assert!(h.x + h.w <= size.0 as f32 && h.y + h.h <= size.1 as f32);
            for o in &all[i + 1..] {
                let apart =
                    h.x + h.w <= o.x || o.x + o.w <= h.x || h.y + h.h <= o.y || o.y + o.h <= h.y;
                assert!(apart, "{h:?} is on {o:?} at {size:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn scales_step_through_what_there_is() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.scaled(1.2);
    keys(&mut a, "Ctrl+Alt+9")?;
    assert_eq!(a.prefs.set.scale, 125);
    keys(&mut a, "Ctrl+Alt+8 Ctrl+Alt+8")?;
    assert_eq!(a.prefs.set.scale, 100);
    while a.scale_step(1).is_ok() {}
    assert_eq!(a.prefs.set.scale, 300);
    assert!(a.scale_text().contains("120% of 300%"));
    keys(&mut a, "Ctrl+Alt+0")?;
    assert_eq!(a.fixed_scale(), None);
    Ok(())
}
