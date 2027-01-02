// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether everything can be read, from the table and on the drawn pages.
use super::*;
use crate::{
    bridge::{Action, Tab},
    paint::audit,
    studio::{shell_tests::*, Studio},
};

fn looks() -> impl Iterator<Item = Look> {
    let steps = |theme| (-1..=3).map(move |contrast| Look { theme, contrast });
    Theme::ALL.into_iter().flat_map(steps)
}
/// Least contrast of body text.
fn least(look: Look) -> f32 {
    match look.theme {
        Theme::HighContrast => 7.,
        _ => 4.5,
    }
}
const HUES: [u32; 14] = [
    ORANGE,
    TEAL,
    BLUE,
    VIOLET,
    PINK,
    GREEN,
    YELLOW,
    LEAF,
    SKY,
    INDIGO,
    CORAL,
    GREY,
    SLATE,
    NEUTRAL_HUE,
];
/// Those of modulators.
const SWAYS: [u32; 8] = [
    SWAY_1, SWAY_2, SWAY_3, SWAY_4, SWAY_5, SWAY_6, SWAY_7, SWAY_8,
];

#[test]
fn text_is_readable_on_its_ground_in_every_theme_and_contrast() {
    let grounds = [
        WELL,
        BASE,
        PANEL,
        RAISED,
        SWAY_ROW,
        ROUTE_ON,
        COST_WELL,
        KEY,
        LANE,
        VOID,
        CANVAS,
        STRIP_TOP,
        STRIP_LOW,
        STATUS,
        HEADER_TOP,
        HEADER_LOW,
        BAR_HIGH,
        BAR_LOW,
        TABS,
        TAB,
        TAB_ON,
        POPUP,
        PLATE,
        PLATE_TOP,
        PLATE_IDLE,
        RULER_TOP,
        RULER_LOW,
        FIELD,
        FIELD_ON,
        CHIP,
        NODE,
        HEAD_CORNER,
        ROW,
        ROW_ON,
    ];
    for look in looks() {
        wear(look);
        let need = least(look);
        let check = |ink: u32, ground: u32| {
            let r = ratio(ink, ground);
            let (a, b) = (lookup(ink), lookup(ground));
            assert!(r >= need, "{look:?}: {a:06x} on {b:06x} is {r:.2}");
        };
        for ground in grounds {
            check(TEXT, ground);
            check(MID, ground);
        }
        // Side notes only lie on the quieter surfaces.
        for ground in [
            WELL, BASE, PANEL, KEY, STRIP_TOP, STATUS, PLATE, BAR_HIGH, NODE, SWAY_ROW, ROUTE_ON,
        ] {
            check(DIM, ground);
        }
        for ground in [LIT, CHIP_LIT, PANEL, WELL, BASE, KEY, STATUS] {
            check(HOT, ground);
            check(TEXT, ground);
        }
        check(ON_RED, RED);
        check(ON_AMBER, RED);
        check(ON_AMBER, AMBER);
        for hue in SWAYS {
            // They write as well as they colour.
            check(hue, SWAY_ROW);
            check(ink_on(hue), hue);
        }
        for hue in HUES {
            // Names on clips, and the hue itself against the empty lane.
            check(ink_on(hue), hue);
            let seen = ratio(hue, BASE);
            assert!(seen >= 3., "{look:?}: {:06x} is {seen:.2}", lookup(hue));
        }
    }
    wear(Look::default());
}

#[test]
fn contrast_steps_and_themes_differ_and_plain_colours_stay() {
    let of = |look| {
        wear(look);
        ratio(DIM, PANEL)
    };
    for theme in Theme::ALL {
        let all: Vec<f32> = (-1..=3)
            .map(|contrast| of(Look { theme, contrast }))
            .collect();
        assert!(all.windows(2).all(|w| w[0] < w[1]), "{theme:?}: {all:?}");
    }
    wear(Look {
        theme: Theme::Light,
        contrast: 0,
    });
    assert!(ratio(TEXT, 0xFFFFFF) > 12. && lookup(0x123456) == 0x123456);
    assert!((ratio(0xFFFFFF, 0) - 21.).abs() < 0.01);
    wear(Look::default());
    assert_eq!(lookup(BASE), 0x121214);
    // Every row has a role that means something.
    assert!(TABLE
        .iter()
        .all(|r| ["t", "l", "s", "o", "c", "x"].contains(&r.0)));
    assert!(TABLE.iter().all(|r| r.1.iter().all(|c| c >> 24 == 0)));
}

/// No drawing code has a colour of its own.
#[test]
fn every_colour_is_in_the_table() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![root.join("workspace.rs"), root.join("paint.rs")];
    // Neither have the parts that hand a colour on to it.
    let mut dirs = vec![root.join("workspace"), root.join("studio")];
    files.push(root.join("studio.rs"));
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let (path, name) = (e.path(), e.file_name());
            match e.file_type().unwrap().is_dir() {
                true => dirs.push(path),
                false if name.to_string_lossy().contains("tests") => {}
                false => files.push(path),
            }
        }
    }
    let pages = files
        .iter()
        .filter(|f| f.starts_with(root.join("workspace")));
    assert!(pages.count() > 14);
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for (n, line) in text.lines().enumerate() {
            let hex = |s: &str| {
                let digits = s.chars().take_while(char::is_ascii_hexdigit).count();
                digits == 6
            };
            let found = line.match_indices("0x").any(|(i, _)| hex(&line[i + 2..]));
            assert!(!found, "{}:{}: name it in theme.rs", f.display(), n + 1);
        }
    }
}

/// Draws the pages in every theme and looks at the pixels below each text.
#[test]
fn pages_are_readable_as_they_are_drawn() -> anyhow::Result<()> {
    let mut poor = std::collections::BTreeMap::new();
    let mut count = 0;
    for theme in Theme::ALL {
        for contrast in [0, 3] {
            let mut a = Studio::new(None)?;
            a.dress(theme, contrast);
            let need = least(Look { theme, contrast });
            let mut page = |a: &mut Studio, name: &str| {
                see(a);
                audit::begin();
                see(a);
                for (text, color, r) in audit::end() {
                    count += 1;
                    // What cannot be used now is meant to stand back.
                    if color != FAINT && r < need {
                        let key = format!("{theme:?} {contrast} {name}: \"{text}\"");
                        poor.insert(key, r);
                    }
                }
            };
            for tab in (0..=crate::studio::modulation::PAGE)
                .map(Tab::Tools)
                .chain([Tab::Devices, Tab::Mixer, Tab::Notes])
            {
                a.action(Action::Tab(tab))?;
                page(&mut a, &format!("{tab:?}"));
            }
            a.patch_key(crate::studio::patch::Key::Load, false)?;
            keys(&mut a, "Esc")?;
            a.action(Action::Select(1))?;
            for k in [
                "Ctrl+F12",
                "3",
                "Ctrl+2",
                "Ctrl+3",
                "Ctrl+1",
                "Ctrl+Alt+J",
                "Alt+P",
            ] {
                keys(&mut a, k)?;
                page(&mut a, k);
            }
            keys(&mut a, "Ctrl+Alt+P")?;
            page(&mut a, "letters");
            keys(&mut a, "Esc Ctrl+Alt+J")?;
            // Modulators below devices and strips, also while one is assigned,
            // and the page with their routes.
            for k in ["Ctrl+1 Shift+U", "Shift+U", "U Tab Enter", "Tab Down"] {
                keys(&mut a, k)?;
                page(&mut a, k);
            }
            for n in 0..crate::audio::modulation::Kind::ALL.len() {
                keys(&mut a, "Ctrl+F11")?;
                page(&mut a, &format!("modulator {n}"));
                keys(&mut a, "D")?;
            }
            for k in ["Ctrl+2", "Ctrl+Shift+F9"] {
                keys(&mut a, k)?;
                page(&mut a, k);
            }
            // Takes in their lanes, armed tracks and the pages for them.
            a.perform(crate::studio::commands::index("record.arm"))?;
            a.lanes_for_tests()?;
            for k in ["F2", "Down", "I", "I"] {
                keys(&mut a, k)?;
                page(&mut a, &format!("takes {k}"));
            }
            a.perform(crate::studio::commands::index("record.page"))?;
            page(&mut a, "record.page");
            for c in ["file.exchange", "project.page", "file.export-options"] {
                a.perform(crate::studio::commands::index(c))?;
                page(&mut a, c);
            }
        }
    }
    assert!(count > 5_000, "only {count} texts seen");
    let list: Vec<String> = poor.iter().map(|(k, r)| format!("{r:.2} {k}")).collect();
    assert!(
        list.is_empty(),
        "{} hard to read:\n{}",
        list.len(),
        list.join("\n")
    );
    Ok(())
}

/// Whatever somebody chooses stands out from the ground and carries its name,
/// in every theme and with every contrast, and what does already is not moved.
#[test]
fn any_color_can_be_seen_and_written_on() {
    for look in looks() {
        wear(look);
        let mut kept = 0;
        for k in 0..16 * 16 * 16u32 {
            let rgb = [(8, 16), (4, 8), (0, 0)].iter().fold(0, |c, (from, to)| c | (((k >> from & 15) * 17) << to));
            let c = seen(rgb);
            kept += u32::from(c == rgb);
            assert!(ratio(c, BASE) >= 3., "{look:?} {rgb:06x} {c:06x}");
            assert!(ratio(ink_on(c), c) >= least(look), "{look:?} {rgb:06x} {c:06x}");
            let fits = ratio(rgb, BASE) >= 3. && ratio(ink_on(rgb), rgb) >= least(look);
            assert_eq!(c == rgb, fits, "{look:?} {rgb:06x}");
        }
        assert!(kept > 500, "{look:?}: {kept}");
    }
    wear(Look::default());
}
