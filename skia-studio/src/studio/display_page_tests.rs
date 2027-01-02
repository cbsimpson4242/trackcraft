// SPDX-License-Identifier: GPL-3.0-or-later
//! The page about the display system, and what follows from it elsewhere. No
//! window is opened: what the system says is made up here.
use super::super::settings::Settings;
use super::*;
use crate::{
    display::{choose, Titles},
    paint::{self, audit},
    studio::shell_tests::*,
    workspace, Viewport, LEAST,
};

const PROTOCOLS: [&str; 9] = [
    "zxdg_decoration_manager_v1",
    "wp_viewporter",
    "wp_fractional_scale_manager_v1",
    "zwp_relative_pointer_manager_v1",
    "zwp_pointer_constraints_v1",
    "zwp_text_input_manager_v3",
    "zwp_primary_selection_device_manager_v1",
    "zwp_keyboard_shortcuts_inhibit_manager_v1",
    "xdg_activation_v1",
];
/// Two displays of different scales, on Wayland or on X11.
pub fn known(a: &mut Studio, wayland: bool) {
    let mut known = Known {
        sdl: (2, 32, 10),
        x_server: true,
        ..Known::default()
    };
    if wayland {
        known.found.globals = PROTOCOLS.map(String::from).to_vec();
        known.found.outputs = vec![
            wayland::Output::simple("DP-1", (0, 0), (2560, 1440), 1.),
            wayland::Output::simple("eDP-1", (2560, 0), (1920, 1200), 1.5),
        ];
    }
    a.display_known(&known, wayland);
    a.display_opened(Outcome {
        system: if wayland {
            System::Wayland
        } else {
            System::X11
        },
        why: "this is made up".into(),
        failed: vec![],
    });
    let sizes = match wayland {
        true => [(2560, 1440), (1280, 800)],
        false => [(2560, 1440), (1920, 1200)],
    };
    let unit = if wayland { 1. } else { 1.5 };
    a.display_survey(
        vec![
            ("One".into(), (0, 0), sizes[0], unit),
            ("Two".into(), (2560, 0), sizes[1], unit),
        ],
        !wayland,
    );
    let id = a.window_ids()[0];
    match wayland {
        true => a.window_drawn(id, (1, 1.5, 1.)),
        false => a.window_drawn(id, (0, 1.5, 1.5)),
    }
}
fn value(a: &Studio, group: &str, label: &str) -> String {
    let all = a.display_page();
    let t = all.iter().find(|t| t.group == group && t.label == label);
    t.unwrap_or_else(|| panic!("no {group}, {label}"))
        .value
        .clone()
}
fn row(a: &Studio, group: &str, label: &str) -> usize {
    let all = &a.panel.tools;
    let at = all
        .iter()
        .position(|t| t.group == group && t.label == label);
    at.unwrap_or_else(|| panic!("no {group}, {label}"))
}

/// A display is asked about again when its size in points changes, and also
/// when only the scale of what is drawn there does.
#[test]
fn a_display_with_another_scale_is_asked_about_again() -> Result<()> {
    let mut a = Studio::new(None)?;
    known(&mut a, true);
    let id = a.window_ids()[0];
    let seen = |second| {
        vec![
            ("One".into(), (0, 0), (2560, 1440), 1.),
            ("Two".into(), (2560, 0), second, 1.),
        ]
    };
    assert!(!outdated(a.known(), &seen((1280, 800))));
    assert!(outdated(a.known(), &seen((1536, 960))));
    assert!(outdated(a.known(), &seen((1280, 800))[..1]));
    a.window_drawn(id, (1, 1.25, 1.));
    assert!(outdated(a.known(), &seen((1280, 800))));
    a.window_drawn(id, (0, 1., 1.));
    assert!(!outdated(a.known(), &seen((1280, 800))));
    Ok(())
}

#[test]
fn the_page_tells_what_is_in_use_and_why() -> Result<()> {
    let mut a = Studio::new(None)?;
    known(&mut a, true);
    a.perform(commands::index("go.display"))?;
    see(&mut a);
    assert_eq!(a.sheet(), Some(controls::Sheet::Display));
    assert_eq!(value(&a, CHOICE, "In use"), "Wayland");
    assert_eq!(value(&a, CHOICE, "Why"), "This is made up");
    assert_eq!(value(&a, CHOICE, "SDL library"), "2.32.10");
    assert_eq!(value(&a, SCREENS, "1 DP-1"), "2560×1440 • 100%");
    assert_eq!(value(&a, SCREENS, "2 eDP-1"), "1920×1200 • 150%");
    assert_eq!(value(&a, WINDOWS, "This window"), "150% • no. 2");
    assert_eq!(value(&a, LIMITS, "Window positions"), "Not restored");
    assert_eq!(value(&a, WORKS, "Title bars"), "By the desktop");
    // Every line says more in the status line, and none of it is an error.
    for k in 0..a.panel.tools.len() {
        see(&mut a);
        let t = &a.panel.tools[k];
        if matches!(t.group, CHOICE | MANNERS) {
            continue;
        }
        let said = t.value.clone();
        a.adjust(k, 1)?;
        assert!(a.status.len() > said.len(), "{}", a.status);
    }
    let k = row(&a, LIMITS, "Window positions");
    click(&mut a, Tool(k))?;
    assert!(a.status.contains("Sizes come back"), "{}", a.status);

    known(&mut a, false);
    see(&mut a);
    assert_eq!(value(&a, CHOICE, "In use"), "X11");
    assert_eq!(value(&a, SCREENS, "2 Two"), "1920×1200 • 150%");
    assert_eq!(value(&a, WINDOWS, "This window"), "150% • no. 1");
    assert_eq!(value(&a, WORKS, "Window positions"), "Restored");
    assert_eq!(value(&a, WORKS, "Scale"), "By the desktop");
    Ok(())
}

#[test]
fn a_first_choice_that_fails_is_told() -> Result<()> {
    let mut a = Studio::new(None)?;
    let facts = choose::Facts {
        session: choose::Session::Wayland,
        wayland: true,
        x11: true,
        drivers: vec!["x11".into(), "wayland".into()],
        sdl: (2, 32, 10),
        egl: true,
        ..Default::default()
    };
    let (_, outcome) = choose::first(choose::plan(&facts), |s| match s {
        System::Wayland => anyhow::bail!("no context"),
        _ => Ok(()),
    })?;
    known(&mut a, false);
    a.display_opened(outcome);
    assert!(a
        .status
        .starts_with("Wayland did not open a window, so X11 is used"));
    assert!(value(&a, CHOICE, "Why").contains("no context"));
    a.open_display()?;
    see(&mut a);
    a.adjust(row(&a, CHOICE, "Why"), 1)?;
    assert!(a.status.contains("no context"), "{}", a.status);
    Ok(())
}

/// Every protocol that is missing has its line, and no line is there twice.
#[test]
fn what_is_missing_has_a_line_of_its_own() {
    let mut full = Known {
        open: true,
        x_server: true,
        ..Known::default()
    };
    full.outcome.system = System::Wayland;
    full.found.globals = PROTOCOLS.map(String::from).to_vec();
    let state = |k: &Known, name: &str| {
        let all = k.traits();
        let found: Vec<_> = all.iter().filter(|t| t.0 == name).collect();
        assert_eq!(found.len(), 1, "{name}");
        assert!(found[0].3.len() > found[0].1.len());
        found[0].2
    };
    for (gone, name) in [
        ("wp_fractional_scale_manager_v1", "Scale"),
        ("zwp_relative_pointer_manager_v1", "Holding the pointer"),
        ("zwp_text_input_manager_v3", "Input methods"),
        (
            "zwp_primary_selection_device_manager_v1",
            "Middle-click paste",
        ),
        (
            "zwp_keyboard_shortcuts_inhibit_manager_v1",
            "Desktop shortcuts",
        ),
    ] {
        assert_eq!(state(&full, name), State::Works, "{name}");
        let mut less = full.clone();
        less.found.globals.retain(|g| g != gone);
        assert_ne!(state(&less, name), State::Works, "{name}");
    }
    full.titles = Titles::Own;
    assert_eq!(state(&full, "Title bars"), State::Partly);
    assert_eq!(state(&full, "Plug-in windows"), State::Works);
    full.x_server = false;
    assert_eq!(state(&full, "Plug-in windows"), State::Not);
    assert!(full.lacks_x());
}

#[test]
fn the_choices_turn_both_ways_and_are_kept() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let mut a = Studio::new(None)?;
    a.load_settings(Some(file.clone()));
    known(&mut a, true);
    a.open_display()?;
    for (group, label) in [
        (CHOICE, "Use"),
        (MANNERS, "Interface scale"),
        (MANNERS, "Pointer on knobs"),
        (MANNERS, "Desktop shortcuts"),
        (MANNERS, "Plug-in windows"),
    ] {
        see(&mut a);
        let (k, was) = (row(&a, group, label), value(&a, group, label));
        a.adjust(k, 1)?;
        assert_ne!(value(&a, group, label), was, "{label}");
        a.adjust(k, -1)?;
        assert_eq!(value(&a, group, label), was, "{label}");
    }
    // A first start takes the language of the system.
    let mut first = Settings::default();
    first.language = a.prefs.set.language.clone();
    assert_eq!(a.prefs.set, first);
    a.adjust(row(&a, CHOICE, "Use"), 1)?;
    assert!(a.status.contains("next start"), "{}", a.status);
    // What is in use now does not change with it.
    assert_eq!(value(&a, CHOICE, "In use"), "Wayland");
    let mut b = Studio::new(None)?;
    b.load_settings(Some(file));
    assert_eq!(b.display_wish(), Wish::Wayland);
    Ok(())
}

#[test]
fn the_pointer_is_held_where_that_helps() -> Result<()> {
    let mut a = Studio::new(None)?;
    known(&mut a, false);
    assert!(!a.holds_pointer(), "X11 stays as it was");
    a.prefer(|s| s.pointer = Pointer::Held);
    assert!(a.holds_pointer());
    known(&mut a, true);
    a.prefer(|s| s.pointer = Pointer::Auto);
    assert!(a.holds_pointer());
    a.prefs.display.known.found.globals.clear();
    assert!(!a.holds_pointer(), "The desktop cannot");
    // Knobs are turned. Faders and clips go where the pointer is.
    let mut a = wide(2)?;
    a.action(Action::Tab(Tab::Mixer))?;
    see(&mut a);
    for (part, turns) in [(Pan(0), true), (Volume(0), false)] {
        see(&mut a);
        let (x, y) = middle(find(&a, part));
        a.press(x, y)?;
        assert_eq!(a.turning(), turns, "{part:?}");
        a.release()?;
        assert!(!a.turning());
    }
    Ok(())
}

#[test]
fn two_fingers_scroll_what_is_smooth_and_step_through_lists() -> Result<()> {
    let mut a = wide(3)?;
    see(&mut a);
    let id = a.window_ids()[0];
    let lanes = middle(find(&a, Action::Arrange(arrange::Part::Field)));
    assert!(a.wheel_smooth(id, lanes));
    hold(&mut a, "Alt");
    assert!(!a.wheel_smooth(id, lanes), "Row heights go by steps");
    hold(&mut a, "");
    let name = middle(find(&a, Select(0)));
    assert!(!a.wheel_smooth(id, name));
    keys(&mut a, "Ctrl+K")?;
    see(&mut a);
    assert!(!a.wheel_smooth(id, lanes), "The palette is a list");
    Ok(())
}

/// The same for the events of a clip and for lanes, also in a further window.
#[test]
fn events_and_lanes_scroll_and_turn_like_the_rest() -> Result<()> {
    use crate::audio::automation::{Owner, Param};
    let mut a = wide(3)?;
    a.strand_show(Owner::Track(0), Param::Pan)?;
    a.action(Action::Tab(Tab::Notes))?;
    a.arrange.focus = false;
    a.perform(commands::index("audio.events"))?;
    see(&mut a);
    see(&mut a);
    let id = a.window_ids()[0];
    let of = |a: &Studio, what: fn(&Action) -> bool| {
        let found = a.hits.iter().rfind(|h| what(&h.action));
        middle(*found.expect("not on show"))
    };
    let area = of(&a, |x| matches!(x, Action::Event(events::Part::Area)));
    let knob = of(&a, |x| matches!(x, Action::Event(events::Part::Knob(_))));
    let graph = |x: &Action| matches!(x, Action::Arrange(arrange::Part::Strand(strands::Part::Graph(_))));
    let graph = of(&a, graph);
    assert!(a.wheel_smooth(id, area) && a.wheel_smooth(id, graph));
    assert!(!a.wheel_smooth(id, knob), "Values go by steps");
    hold(&mut a, "Alt");
    assert!(!a.wheel_smooth(id, graph), "Row heights go by steps");
    hold(&mut a, "");
    a.press(knob.0, knob.1)?;
    assert!(a.turning());
    a.release()?;
    assert!(!a.turning());
    // Points and events go where the pointer is.
    a.press(graph.0, graph.1)?;
    assert!(!a.turning());
    a.release()
}

/// The page and its settings came later. A file from before opens with what it
/// says and is left as it is until something is changed, and then keeps all of
/// it. A project knows nothing of displays.
#[test]
fn settings_and_projects_from_before_stay_as_they_are() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let mut old = serde_json::to_value(Settings::default())?;
    let map = old.as_object_mut().context("no settings")?;
    for later in ["display", "pointer", "desktop_keys", "plugins_above"] {
        assert!(map.remove(later).is_some(), "{later}");
    }
    map.insert("scale".into(), 125.into());
    map.insert("autosave".into(), 10.into());
    map.insert("of a later version".into(), "kept".into());
    let text = serde_json::to_string_pretty(&old)?;
    std::fs::write(&file, &text)?;
    let mut a = wide(3)?;
    a.load_settings(Some(file.clone()));
    assert!(!a.status.contains("not understood"), "{}", a.status);
    let s = &a.prefs.set;
    assert_eq!((s.scale, s.autosave, s.display), (125, 10, Wish::Auto));
    assert_eq!((s.pointer, s.desktop_keys, s.plugins_above), (Pointer::Auto, false, true));
    known(&mut a, true);
    a.open_display()?;
    see(&mut a);
    assert_eq!(std::fs::read_to_string(&file)?, text);

    let bytes = |a: &Studio| -> Result<Vec<u8>> {
        let file = dir.path().join("a.tcs");
        a.now.session.save(&file, true)?;
        Ok(std::fs::read(file)?)
    };
    let (before, steps) = (bytes(&a)?, steps(&a));
    for k in 0..a.panel.tools.len() {
        if a.panel.tools[k].label != "Back to settings" {
            a.adjust(k, 1)?;
            see(&mut a);
        }
    }
    assert!(bytes(&a)? == before, "the project has changed");
    assert_eq!((a.undo.len(), a.dirty()), (steps, false));
    let new: serde_json::Value = serde_json::from_slice(&std::fs::read(&file)?)?;
    assert_eq!(new["autosave"], 10);
    assert_eq!(new["of a later version"], "kept");
    assert_eq!(new["display"], "wayland");
    Ok(())
}

#[test]
fn words_from_the_middle_button_fit_the_field() -> Result<()> {
    let mut a = Studio::new(None)?;
    keys(&mut a, "Ctrl+K")?;
    see(&mut a);
    a.type_words("inter\nface\t scale\u{7}")?;
    let palette = a.desk.palette.as_ref().context("The palette")?;
    assert_eq!(palette.query, "interface scale");
    a.type_words("")?;
    Ok(())
}

/// The sizes of windows are kept in other units on each system.
#[test]
fn kept_windows_have_the_same_size_on_both_systems() -> Result<()> {
    let mut a = Studio::new(None)?;
    known(&mut a, false);
    let id = a.window_ids()[0];
    let place = displays::Place {
        x: 30,
        y: 40,
        w: 1800,
        h: 1200,
        ..Default::default()
    };
    a.windows_start(vec![]);
    a.window_placed(id, place);
    a.windows_keep();
    let kept = |a: &Studio| {
        let mut b = Studio::new(None).unwrap();
        b.prefs.set = a.prefs.set.clone();
        b
    };
    let mut b = kept(&a);
    known(&mut b, true);
    b.windows_start(vec![]);
    let p = b.window_go(b.window_ids()[0]).context("A place")?;
    assert_eq!((p.w, p.h), (1200, 800));
    let mut c = kept(&a);
    known(&mut c, false);
    c.windows_start(vec![]);
    let p = c.window_go(c.window_ids()[0]).context("A place")?;
    assert_eq!((p.x, p.y, p.w, p.h), (30, 40, 1800, 1200));
    Ok(())
}

/// VST3 has windows for X11 alone. CLAP may have one for Wayland.
#[test]
fn plugins_say_when_their_window_needs_xwayland() {
    let mut a = Studio::new(None).unwrap();
    let ask = |a: &Studio, name: &str| a.plugin_window_refusal(Path::new(name));
    known(&mut a, true);
    assert_eq!(ask(&a, "/x/A.vst3"), None);
    a.prefs.display.known.x_server = false;
    assert_eq!(ask(&a, "/x/A.vst3"), Some("Needs XWayland"));
    assert_eq!(ask(&a, "/x/A.clap"), None);
    assert!(a.plugin_beside_x());
    known(&mut a, false);
    assert!(!a.plugin_beside_x());
}

// ----------------------------------------------------------------- sharp

/// Pixels for a point on the displays that people have.
pub const SCALES: [f32; 6] = [1., 1.25, 1.5, 1.75, 2., 2.5];

/// A frame at a scale, as a window of so many points shows it.
pub fn drawn(a: &mut Studio, (w, h): (u32, u32), dense: f32) -> skia_safe::Bitmap {
    let pixels = |n: u32| (n as f32 * dense).round() as u32;
    let size = (pixels(w), pixels(h));
    let (v, ..) = Viewport::on((w, h), size, 1., a.fixed_scale(), LEAST, 0.);
    let info = (size.0 as i32, size.1 as i32);
    let mut surface = skia_safe::surfaces::raster_n32_premul(info).unwrap();
    a.tick().unwrap();
    a.refresh_tools(v.height);
    let mut hits = vec![];
    let canvas = surface.canvas();
    canvas.scale((v.sx, v.sy));
    workspace::draw(
        &mut paint::Draw {
            canvas,
            fonts: &fonts(),
            hits: &mut hits,
            sx: v.sx,
            sy: v.sy,
        },
        &a.view(),
        v.width,
        v.height,
    );
    a.hits = hits;
    let mut out = skia_safe::Bitmap::new();
    out.alloc_pixels_flags(&surface.image_info());
    assert!(surface.read_pixels_to_bitmap(&out, (0, 0)));
    out
}

/// The page has room for whole words at every scale, in the smallest window
/// and in a usual one.
#[test]
fn the_page_fits_at_every_scale() -> Result<()> {
    for wayland in [true, false] {
        for size in SIZES {
            for s in SCALES {
                let mut a = Studio::new(None)?;
                known(&mut a, wayland);
                a.open_display()?;
                drawn(&mut a, size, s);
                audit::begin();
                drawn(&mut a, size, s);
                let seen = audit::end();
                for t in &a.panel.tools {
                    for text in [t.label.as_ref(), t.value.as_str()] {
                        let there = text.is_empty() || seen.iter().any(|s| s.0 == text);
                        assert!(there, "\"{text}\" is cut at {size:?}, {s}");
                    }
                }
                let n = a.panel.tools.len();
                for h in (0..n).map(|i| find(&a, Tool(i))) {
                    assert!(h.w >= 150. && h.h >= 17., "{h:?} at {size:?}");
                    let (w, l) = (size.0 as f32 + 0.5, size.1 as f32 + 0.5);
                    assert!(h.x + h.w <= w && h.y + h.h <= l, "{h:?}");
                }
            }
        }
    }
    Ok(())
}
