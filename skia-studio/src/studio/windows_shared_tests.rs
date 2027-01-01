// SPDX-License-Identifier: GPL-3.0-or-later
//! What other parts of the program do where there are several windows: the
//! browser, the help, the audio page and the list of devices.
use super::*;
use crate::{
    session::rig::Kind as Rig,
    studio::{
        browser::{
            tests::{begin, search, settle},
            Part as Found, Place as Spot,
        },
        nest::{edits::New, edits::Where, tree::Item, Part as Nested},
    },
};

/// Which windows show something of this sort.
fn having(a: &mut Studio, what: fn(&Action) -> bool) -> Vec<bool> {
    seen(a);
    let n = a.window_ids().len();
    (0..n)
        .map(|w| a.window_hits(w).iter().any(|h| what(&h.action)))
        .collect()
}
fn browsers(a: &mut Studio) -> Vec<bool> {
    having(a, |x| matches!(x, Action::Library(_)))
}
fn helps(a: &mut Studio) -> Vec<bool> {
    having(a, |x| matches!(x, Action::Help(_)))
}
fn topic(a: &Studio) -> String {
    let p = a.desk.help.panel.as_ref();
    p.map_or(String::new(), |p| p.reader.place.topic.clone())
}
fn enter(a: &mut Studio, w: usize) {
    a.window_enter(a.window_ids()[w]);
}

#[test]
fn the_browser_goes_to_the_window_that_asks_for_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = with_windows(3)?;
    begin(&mut a, dir.path());
    assert_eq!(browsers(&mut a), [false; 3]);
    press(&mut a, 0, "Ctrl+B")?;
    assert_eq!(browsers(&mut a), [true, false, false]);
    assert!(a.typing());
    settle(&mut a)?;
    // The same key in another window brings it there, beside the mixer.
    a.window_pane(1, 0);
    assert!(!a.typing(), "the other window has its own keys");
    press(&mut a, 1, "Ctrl+B")?;
    assert_eq!(browsers(&mut a), [false, true, false]);
    search(&mut a, "reverb")?;
    let n = a.browser.count();
    assert!(n > 0);
    // From the page below the mixer as well.
    press(&mut a, 1, "Ctrl+B")?;
    assert_eq!(browsers(&mut a), [false; 3]);
    a.window_pane(1, 1);
    press(&mut a, 1, "Ctrl+B")?;
    assert_eq!(browsers(&mut a), [false, true, false]);
    assert_eq!(a.window_seat(), (1, 0));
    // A window with nothing but pages has it on top.
    press(&mut a, 2, "Ctrl+B")?;
    assert_eq!(browsers(&mut a), [false, false, true]);
    enter(&mut a, 2);
    assert!(a.browser_over());
    enter(&mut a, 0);
    assert!(!a.browser_over() && !a.typing());
    press(&mut a, 2, "Esc")?;
    assert_eq!(browsers(&mut a), [false; 3]);
    // Closing its window brings the browser along to the main one.
    a.window_pane(1, 0);
    press(&mut a, 1, "Ctrl+B")?;
    press(&mut a, 1, "Ctrl+Alt+Shift+0")?;
    assert_eq!(browsers(&mut a), [true, false]);
    // It uses what is chosen, wherever it is.
    enter(&mut a, 0);
    a.now.track = 2;
    press(&mut a, 0, "Ctrl+B")?;
    if !a.typing() {
        press(&mut a, 0, "Ctrl+B")?;
    }
    search(&mut a, "echo")?;
    let count = |a: &Studio| a.now.session.tracks[2].lane.sound.len();
    let before = count(&a);
    press(&mut a, 0, "Enter")?;
    settle(&mut a)?;
    assert!(count(&a) > before, "{}", a.status);
    Ok(())
}

#[test]
fn a_result_is_dragged_from_one_window_into_another() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = with_windows(2)?;
    begin(&mut a, dir.path());
    press(&mut a, 0, "Ctrl+B")?;
    settle(&mut a)?;
    search(&mut a, "echo")?;
    let ids = a.window_ids();
    let count = |a: &Studio, n: usize| a.now.session.tracks[n].lane.sound.len();
    let before = count(&a, 4);
    // Onto the strip of the fifth track in the mixer of the other window.
    let carry = |a: &mut Studio, to: (f32, f32)| -> Result<()> {
        seen(a);
        let (x, y) = spot(a, 0, Action::Library(Found::Row(0)));
        a.window_enter(ids[0]);
        a.window_press(x, y)?;
        a.window_motion(ids[0], x - 20., y);
        a.window_motion(ids[0], 1500. + to.0, to.1);
        seen(a);
        // The head of the window over there takes nothing.
        let there = a.windows.away.map(|w| w.0);
        assert_eq!(there, (to.1 > 100.).then_some(1));
        a.window_motion(ids[0], 1500. + to.0, to.1);
        a.window_release()
    };
    let strip = spot(&mut a, 1, Mute(4));
    carry(&mut a, strip)?;
    settle(&mut a)?;
    assert_eq!(count(&a, 4), before + 1, "{}", a.status);
    // Where nothing takes it, nothing changes, and nothing is held any more.
    let before = bytes(&a);
    assert!(carry(&mut a, (700., 20.)).is_err());
    settle(&mut a)?;
    assert!(bytes(&a) == before);
    assert!(a.browser.carry.is_none() && a.windows.away.is_none());
    Ok(())
}

#[test]
fn every_window_has_its_own_help_and_pinned_help_follows_from_afar() -> Result<()> {
    let mut a = with_windows(2)?;
    a.window_pane(1, 1);
    press(&mut a, 1, "Shift+F1")?;
    assert_eq!(helps(&mut a), [false, true]);
    assert!(topic(&a).starts_with("page.launch"), "{}", topic(&a));
    // The main window has none, and its keys are free.
    enter(&mut a, 0);
    assert!(a.desk.help.panel.is_none() && a.help_layer().is_none());
    press(&mut a, 0, "Shift+F1")?;
    assert_eq!(helps(&mut a), [true, true]);
    press(&mut a, 0, "Esc")?;
    assert_eq!(helps(&mut a), [false, true]);
    // Pinned, the one over there tells about what is done here.
    enter(&mut a, 1);
    a.help_key(help::Key::Pin)?;
    enter(&mut a, 0);
    run(&mut a, "go.settings")?;
    a.focus_panel();
    let i = a.control(controls::Sheet::Settings, "Displays", "Profile");
    a.panel.focus = i;
    seen(&mut a);
    enter(&mut a, 1);
    assert_eq!(topic(&a), "page.settings");
    // The manual lies over one window, and the other goes on.
    press(&mut a, 1, "Shift+F8")?;
    seen(&mut a);
    assert!(a.typing());
    enter(&mut a, 0);
    assert!(!a.typing());
    press(&mut a, 0, "L")?;
    // With its window closed, the help is in the main one.
    press(&mut a, 1, "Esc")?;
    press(&mut a, 1, "Ctrl+Alt+Shift+0")?;
    assert_eq!(helps(&mut a), [true]);
    Ok(())
}

/// Notes about controls and the card of the tour are in one window only.
#[test]
fn notes_and_the_tour_are_where_the_user_is() -> Result<()> {
    let mut a = with_windows(2)?;
    a.desk.help.live = true;
    let notes = |a: &mut Studio| -> Vec<Vec<u8>> {
        let ids = a.window_ids();
        ids.iter()
            .map(|id| draw(a, *id, SIZES[0]))
            .map(|b| b.peek_pixels().unwrap().bytes().unwrap().to_vec())
            .collect()
    };
    // The pointer rests on a strip in the second window, while the main one
    // has the keys.
    enter(&mut a, 0);
    let (x, y) = spot(&mut a, 1, Mute(3));
    a.window_motion(a.window_ids()[1], x, y);
    a.tick()?;
    a.desk.help.hint.shown = None;
    let before = notes(&mut a);
    a.hint_wait_over();
    a.tick()?;
    assert_eq!(a.desk.help.hint.shown, Some(Mute(3)));
    let after = notes(&mut a);
    assert!(before[0] == after[0], "the main window shows a note");
    assert!(before[1] != after[1], "the note is missing");
    a.desk.help.tour = Some(help::tour::Tour::offer());
    a.desk.help.hint.shown = None;
    assert_eq!(helps(&mut a), [true, false]);
    enter(&mut a, 1);
    assert_eq!(helps(&mut a), [false, true]);
    Ok(())
}

#[test]
fn the_audio_page_and_containers_stay_on_a_screen_of_their_own() -> Result<()> {
    let mut a = with_windows(2)?;
    enter(&mut a, 0);
    run(&mut a, "go.audio")?;
    a.focus_panel();
    press(&mut a, 0, "Ctrl+Alt+Shift+.")?;
    seen(&mut a);
    assert!(titles(&a)[1].contains("Audio"), "{:?}", titles(&a));
    assert!(!titles(&a)[0].contains("Audio"), "{:?}", titles(&a));

    let mut a = with_windows(2)?;
    a.window_pane(1, 1);
    run(&mut a, "go.audio")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Devices", "Mixer, Audio"]);
    // The main window goes on to other pages, and the audio page stays.
    enter(&mut a, 0);
    run(&mut a, "go.settings")?;
    run(&mut a, "go.notes")?;
    seen(&mut a);
    assert_eq!(titles(&a), ["Arrangement, Notes", "Mixer, Audio"]);
    assert!(!a.wires.open);
    assert!(a.windows.others().any(|o| o.listens().is_some()));

    // The page of a container in one window, the list of devices in the other.
    let mut a = with_windows(2)?;
    enter(&mut a, 0);
    a.now.session.tracks[1].lane.sequence = Some(crate::session::sequence::Sequence::new(120, 4));
    a.now.track = 1;
    a.nest_add(New::Rig(Rig::Layers), Where::Behind)?;
    a.window_pane(1, 1);
    a.open_container()?;
    seen(&mut a);
    a.windows_settle();
    enter(&mut a, 1);
    assert!(a.container_open(), "{:?}", titles(&a));
    enter(&mut a, 0);
    run(&mut a, "go.devices")?;
    assert!(!a.container_open());
    a.tree_enter()?;
    seen(&mut a);
    assert!(a.tree_ready());
    let rows = |x: &Action| matches!(x, Action::Nest(Nested::Row(_)));
    assert_eq!(having(&mut a, rows), [true, false]);
    // The list has the keys in its own window only.
    enter(&mut a, 1);
    assert!(!a.tree_ready() && a.container_open());
    // What is added there is in the list here.
    let n = a.tree().len();
    a.nest_add(New::Layer, Where::Behind)?;
    seen(&mut a);
    enter(&mut a, 0);
    assert!(a.tree_ready() && a.tree().len() > n);
    assert!(matches!(
        a.chosen_device().map(|r| r.item),
        Some(Item::Cell(_))
    ));
    Ok(())
}

/// Settings of a synth in one window, its wavetables in the other, and each
/// of them stays on its page.
#[test]
fn instrument_pages_are_open_for_each_window_by_itself() -> Result<()> {
    use crate::audio::instruments::Kind as Inst;
    let mut a = with_windows(2)?;
    enter(&mut a, 0);
    a.now.session.tracks[1].lane.sequence = Some(crate::session::sequence::Sequence::new(120, 4));
    a.now.track = 1;
    run(&mut a, "go.notes")?;
    let plays = |a: &mut Studio, kind: Inst| {
        let q = a.now.session.tracks[1].lane.sequence.as_mut().unwrap();
        q.play_with(crate::audio::instruments::Patch::new(kind));
    };
    plays(&mut a, Inst::Wavetable);
    let title = |a: &Studio| {
        let tools = a.midi_tools();
        let of = |label: &str| tools.iter().find(|t| t.label == label);
        let page = of("Page").map(|t| t.value.clone());
        (page, of("Oscillator").map(|t| t.value.clone()))
    };
    let turn = |a: &mut Studio, want: &str| -> Result<()> {
        for _ in 0..12 {
            if title(a).0.as_deref() == Some(want) {
                return Ok(());
            }
            a.midi_tool(0, 1)?;
        }
        panic!("no page {want}, only {:?}", title(a));
    };
    // The page with the stack here, that of the second oscillator there.
    a.open_instrument()?;
    let first = title(&a).0.unwrap();
    turn(&mut a, "LFO 1, voices")?;
    assert!(a.midi_tools().iter().any(|t| t.label == "Stacked voices"));
    seen(&mut a);
    a.window_pane(1, 1);
    a.open_instrument()?;
    assert_eq!(title(&a).0, Some(first), "it begins at the front");
    turn(&mut a, "Wavetables")?;
    let at = a.midi_tools();
    let at = at.iter().position(|t| t.label == "Oscillator").unwrap();
    a.midi_tool(at, 1)?;
    seen(&mut a);
    for _ in 0..2 {
        enter(&mut a, 0);
        assert_eq!(title(&a), (Some("LFO 1, voices".into()), None));
        enter(&mut a, 1);
        let there = (Some("Wavetables".into()), Some("2 of 2".into()));
        assert_eq!(title(&a), there);
        seen(&mut a);
    }
    // One instrument for both of them, whatever it becomes.
    enter(&mut a, 0);
    plays(&mut a, Inst::Parts);
    seen(&mut a);
    assert!(a.midi_tools().iter().any(|t| t.label == "Page"));
    enter(&mut a, 1);
    assert_eq!(a.inst().unwrap().patch.kind, Inst::Parts);
    seen(&mut a);
    Ok(())
}

/// Where the browser, the help and the audio page are comes back with a
/// profile, also in the next run of the program.
#[test]
fn profiles_keep_where_the_browser_the_help_and_the_audio_page_are() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        begin(&mut a, dir.path());
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    let mut a = start()?;
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    // The browser beside the arrangement, the audio page in place of the
    // devices, and the help over them.
    press(&mut a, 0, "Ctrl+B")?;
    press(&mut a, 0, "Esc")?;
    a.window_pane(1, 1);
    run(&mut a, "go.audio")?;
    press(&mut a, 1, "Shift+F1")?;
    seen(&mut a);
    let told = topic(&a);
    assert!(told.starts_with("page.audio"), "{told}");
    let kept = titles(&a);
    assert_eq!(kept, ["Arrangement", "Notes, Audio"]);
    // Settings are looked at in between. They are not kept as the page.
    run(&mut a, "go.settings")?;
    a.windows_use("small")?;
    assert_eq!((browsers(&mut a), helps(&mut a)).0.len(), 1);
    a.windows_use("dual-edit")?;
    let check = |a: &mut Studio| {
        side_by_side(a);
        assert_eq!(browsers(a), [true, false]);
        assert_eq!(helps(a), [false, true]);
        assert_eq!(a.windows.list[1].panes.len(), 2);
        enter(a, 1);
        assert_eq!(topic(a), told);
        assert!(!a.typing());
    };
    check(&mut a);
    a.windows_keep();
    drop(a);
    let mut b = start()?;
    check(&mut b);
    let pinned = |a: &Studio| a.desk.help.panel.as_ref().is_some_and(|p| p.pinned);
    assert!(!pinned(&b));
    b.help_key(help::Key::Pin)?;
    b.windows_keep();
    let mut b = start()?;
    enter(&mut b, 1);
    assert!(pinned(&b));
    assert_eq!(titles(&b), kept);
    // One window remembers the browser and the help, too.
    b.windows_use("")?;
    seen(&mut b);
    if browsers(&mut b) != [true] {
        press(&mut b, 0, "Ctrl+B")?;
    }
    b.windows_keep();
    let mut c = start()?;
    assert_eq!(browsers(&mut c), [true]);
    assert_eq!(c.browser.shown, Some(Spot::Panel));
    run(&mut c, "display.reset")?;
    // What was kept by an earlier version still counts.
    let old = r#"{"at":"dual-mixer","fold":false,"kept":{"dual-mixer":[
        {"panels":[{"show":"both","page":"devices","share":1.0}]},
        {"panels":[{"show":"upper","share":1.0},{"show":"lower","page":"library","share":2.0}]}
    ]}}"#;
    let old: displays::Store = serde_json::from_str(old)?;
    assert!(old.valid());
    c.prefer(|s| s.windows = old);
    c.windows_start(TWO.to_vec());
    seen(&mut c);
    assert_eq!(c.window_ids().len(), 2);
    Ok(())
}

/// A window that goes away while its browser tries a preset, or while a form
/// is filled in, leaves neither half a change nor lost text.
#[test]
fn a_window_with_the_browser_on_top_closes_cleanly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = with_windows(2)?;
    begin(&mut a, dir.path());
    enter(&mut a, 0);
    a.now.track = 0;
    a.nest_add(New::Module(crate::audio::sound::Kind::Echo), Where::Behind)?;
    let before = bytes(&a);
    a.window_pane(1, 1);
    run(&mut a, "go.device")?;
    press(&mut a, 1, "Ctrl+Shift+J")?;
    settle(&mut a)?;
    assert!(a.browser_over());
    press(&mut a, 1, "Down")?;
    settle(&mut a)?;
    a.window_close(a.window_ids()[1])?;
    assert!(!a.browser_over());
    assert!(bytes(&a) == before, "the preset that was tried stayed");
    // The form for a new preset goes on in the main window.
    a.window_open(2)?;
    side_by_side(&mut a);
    a.window_pane(1, 1);
    run(&mut a, "go.device")?;
    press(&mut a, 1, "Ctrl+Shift+K")?;
    a.type_text(" Harbour")?;
    let ids = a.window_ids();
    enter(&mut a, 0);
    assert!(!a.browser_over());
    a.window_close(ids[1])?;
    seen(&mut a);
    assert!(a.browser_over() && a.typing());
    let form = a.browser.form.as_ref().context("no form")?;
    assert!(form.fields.iter().any(|f| f.text.contains("Harbour")));
    press(&mut a, 0, "Esc")?;
    assert!(!a.browser_over());
    Ok(())
}

/// The new parts fit into every profile and size, with the help and the
/// browser open.
#[test]
fn help_and_browser_are_inside_every_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for id in PROFILES {
        for size in [(1440, 900), (1160, 740), (990, 560)] {
            let mut a = wide(12)?;
            begin(&mut a, dir.path());
            a.windows_start(TWO.to_vec());
            a.windows_use(id)?;
            side_by_side(&mut a);
            all(&mut a, size);
            for k in ["Ctrl+Shift+W", "Esc", "Ctrl+B", "Shift+F1", "Shift+F8"] {
                press(&mut a, 0, k)?;
                all(&mut a, size);
                settle(&mut a)?;
                for w in 0..a.window_ids().len() {
                    for h in a.window_hits(w) {
                        if !matches!(h.action, Action::Library(_) | Action::Help(_)) {
                            continue;
                        }
                        let inside = h.x >= -0.5
                            && h.y >= -0.5
                            && h.x + h.w <= size.0 as f32 + 0.5
                            && h.y + h.h <= size.1 as f32 + 0.5;
                        let what = format!("{id} {size:?} {k}: {h:?}");
                        assert!(inside || (size.1 < 700 && !a.touch_layout()), "{what}");
                    }
                }
            }
        }
    }
    Ok(())
}

/// Another project comes into the same windows, with the browser, the help and
/// the audio page where they are.
#[test]
fn projects_change_under_the_browser_the_help_and_the_audio_page() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = with_windows(3)?;
    begin(&mut a, dir.path());
    // A project without edits would make way for the next one.
    tap(&mut a, 1, Mute(3))?;
    let last = a.windows.list[2].panes.len() - 1;
    a.window_pane(2, last);
    run(&mut a, "go.audio")?;
    press(&mut a, 2, "Shift+F1")?;
    a.window_pane(1, 0);
    press(&mut a, 1, "Ctrl+B")?;
    press(&mut a, 1, "Esc")?;
    enter(&mut a, 0);
    let shown = titles(&a);
    assert!(shown[2].contains("Audio"), "{shown:?}");
    a.tab_open(wide(2)?)?;
    a.windows_settle();
    for (tab, tracks) in [(1, 2), (0, 12), (1, 2)] {
        a.tab_show(tab)?;
        a.windows_settle();
        assert_eq!(browsers(&mut a), [false, true, false]);
        assert_eq!(helps(&mut a), [false, false, true]);
        assert_eq!(
            (a.now.session.tracks.len(), titles(&a)),
            (tracks, shown.clone())
        );
        // From any of the windows.
        enter(&mut a, tab + 1);
    }
    // The browser works on the project that is here now.
    a.now.track = 1;
    let count = |a: &Studio| a.now.session.tracks[1].lane.sound.len();
    let before = count(&a);
    enter(&mut a, 0);
    press(&mut a, 1, "Ctrl+B")?;
    if !a.typing() {
        press(&mut a, 1, "Ctrl+B")?;
    }
    search(&mut a, "echo")?;
    press(&mut a, 1, "Enter")?;
    settle(&mut a)?;
    assert!(count(&a) > before, "{}", a.status);
    Ok(())
}

/// The tools of the arrangement keep apart beside the browser, however small
/// that leaves it.
#[test]
fn tools_beside_the_browser_do_not_overlap() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for id in ["", "small", "tablet"] {
        for size in [(1440, 900), (1160, 740), (990, 560)] {
            let mut a = wide(4)?;
            begin(&mut a, dir.path());
            a.windows_start(TWO.to_vec());
            a.windows_use(id)?;
            run(&mut a, "view.arrange")?;
            all(&mut a, size);
            press(&mut a, 0, "Ctrl+B")?;
            all(&mut a, size);
            let tools = [
                Snap, Split, Duplicate, Delete, Previous, Next, ZoomOut, ZoomIn, Fit,
            ];
            let hits = a.window_hits(0);
            let hits = hits.iter().filter(|h| tools.contains(&h.action));
            // In one row, which leaves out the same in the bar for touch.
            let mut row: Vec<_> = hits.filter(|h| h.h < 30.).collect();
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
            assert!(row.len() >= 6, "{id} {size:?}: {row:?}");
            for two in row.windows(2) {
                let same = (two[0].y - two[1].y).abs() < 1.;
                let apart = two[0].x + two[0].w <= two[1].x + 0.5;
                assert!(!same || apart, "{id} {size:?}: {two:?}");
            }
        }
    }
    Ok(())
}

/// The crossfader and the cue in one window, what is bounced in another, and
/// a profile that remembers both.
#[test]
fn the_cue_page_and_the_bounce_page_stay_in_their_windows() -> Result<()> {
    let mut a = with_windows(3)?;
    a.window_pane(1, 1);
    run(&mut a, "go.cue")?;
    a.window_pane(2, 0);
    run(&mut a, "bounce.page")?;
    seen(&mut a);
    let named = titles(&a);
    assert!(named[1].ends_with("Cue"), "{named:?}");
    assert!(named[2].contains("Bounce"), "{named:?}");
    // The main window goes through the pages that these stand in for.
    enter(&mut a, 0);
    for (id, name) in [("go.session", "Session"), ("go.clip", "Clip")] {
        run(&mut a, id)?;
        seen(&mut a);
        let now = titles(&a);
        assert!(now[0].ends_with(name), "{now:?}");
        assert_eq!(now[1..], named[1..]);
        assert!(!a.phones.open && !a.printer.page);
    }
    // Each has its own tools, and they work on the one project.
    enter(&mut a, 1);
    assert!(a.phones.open && !a.printer.page);
    press(&mut a, 1, "Tab")?;
    press(&mut a, 1, "Right")?;
    seen(&mut a);
    enter(&mut a, 2);
    assert!(a.printer.page && !a.phones.open);

    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    let mut a = start()?;
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    a.window_pane(1, 1);
    run(&mut a, "go.cue")?;
    seen(&mut a);
    let kept = titles(&a);
    assert_eq!(kept, ["Arrangement", "Notes, Cue"]);
    a.windows_use("small")?;
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    assert_eq!(titles(&a), kept);
    // Settings are looked at in between, and are not kept as the page.
    a.window_pane(1, 1);
    run(&mut a, "go.settings")?;
    a.windows_keep();
    let mut a = start()?;
    assert_eq!(titles(&a), kept);
    a.window_pane(1, 0);
    run(&mut a, "bounce.page")?;
    seen(&mut a);
    let kept = titles(&a);
    assert!(
        kept[1].contains("Bounce") && kept[1].contains("Cue"),
        "{kept:?}"
    );
    a.windows_keep();
    drop(a);
    let a = start()?;
    assert_eq!(titles(&a), kept);
    Ok(())
}
/// A comment is written in one window while the others go on, and is lost with
/// none of them.
#[test]
fn a_comment_is_written_in_one_window_and_the_others_go_on() -> Result<()> {
    let mut a = with_windows(2)?;
    enter(&mut a, 0);
    a.pick_tracks(vec![1]);
    (a.arrange.focus, a.arrange.on) = (true, arrange::On::Tracks);
    press(&mut a, 0, "Ctrl+Alt+Q")?;
    assert!(a.commenting());
    a.type_text("Too loud")?;
    let writes = |a: &mut Studio| having(a, |x| matches!(x, Action::Overlay(Spot::Field)));
    use crate::bridge::Spot;
    assert_eq!(writes(&mut a), [true, false]);
    enter(&mut a, 1);
    assert!(!a.commenting());
    // Something else changes there, but not what the comment is about.
    a.arrange_mark("Mute", |s| {
        s.tracks[0].lane.mute ^= true;
        Ok(())
    })?;
    seen(&mut a);
    enter(&mut a, 0);
    assert!(a.commenting());
    press(&mut a, 0, "Ctrl+Enter")?;
    assert_eq!(a.now.session.tracks[1].lane.comment, "Too loud");
    // Another track in its place does not get what was meant for this one.
    press(&mut a, 0, "Ctrl+Alt+Q")?;
    a.type_text(" indeed")?;
    enter(&mut a, 1);
    a.arrange_mark("Remove", |s| {
        s.tracks.remove(1);
        Ok(())
    })?;
    seen(&mut a);
    enter(&mut a, 0);
    let said = press(&mut a, 0, "Ctrl+Enter").unwrap_err().to_string();
    assert!(said.contains("another window"), "{said}");
    assert!(a.commenting(), "the text is still there");
    press(&mut a, 0, "Esc")?;
    // The text goes to the main window when its own closes.
    enter(&mut a, 1);
    press(&mut a, 1, "Ctrl+Alt+Shift+Q")?;
    a.type_text("Half a word")?;
    let id = a.window_ids()[1];
    a.window_close(id)?;
    seen(&mut a);
    enter(&mut a, 0);
    assert!(a.commenting());
    press(&mut a, 0, "Ctrl+Enter")?;
    assert_eq!(a.now.session.info.comments, "Half a word");
    Ok(())
}
/// The controllers in one window and the network page in another, each with its
/// own tools and its own place in the list.
#[test]
fn the_controllers_and_the_network_page_stay_in_their_windows() -> Result<()> {
    use control::pages::Kind;
    let mut a = with_windows(3)?;
    for (w, id) in [(1, "go.controllers"), (2, "go.network")] {
        a.window_pane(w, 0);
        run(&mut a, id)?;
    }
    seen(&mut a);
    let named = titles(&a);
    assert!(named[1].ends_with("Controllers"), "{named:?}");
    assert!(named[2].contains("Network control"), "{named:?}");
    enter(&mut a, 0);
    for id in ["go.session", "go.clip", "go.mixer"] {
        run(&mut a, id)?;
        seen(&mut a);
        assert_eq!(titles(&a)[1..], named[1..]);
        assert_eq!(a.control_page(), None);
    }
    for (w, kind) in [(1, Kind::Controllers), (2, Kind::Network)] {
        enter(&mut a, w);
        assert_eq!(a.control_page(), Some(kind));
        a.control.page.station.back = w;
        // The keys of the page reach it in its own window.
        press(&mut a, w, "Tab")?;
        press(&mut a, w, "Tab")?;
        assert_eq!(a.control_page(), Some(kind));
    }
    for w in [1, 2, 0] {
        enter(&mut a, w);
        assert_eq!(a.control.page.station.back, w);
    }

    // A profile remembers the page like any other.
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    for id in ["go.controllers", "go.network"] {
        let mut a = start()?;
        a.windows_use("dual-edit")?;
        side_by_side(&mut a);
        seen(&mut a);
        a.window_pane(1, 1);
        run(&mut a, id)?;
        seen(&mut a);
        let kept = titles(&a);
        a.windows_use("small")?;
        a.windows_use("dual-edit")?;
        side_by_side(&mut a);
        seen(&mut a);
        assert_eq!(titles(&a), kept);
        a.windows_keep();
        drop(a);
        let a = start()?;
        assert_eq!(titles(&a), kept);
        assert!(a.controls_shown(match id {
            "go.network" => Kind::Network,
            _ => Kind::Controllers,
        }));
    }
    Ok(())
}

/// Lanes in two windows: one project, but each window has its own keys, its
/// own list and its own place in what it shows.
#[test]
fn a_lane_is_edited_in_one_window_and_drawn_in_both() -> Result<()> {
    use crate::audio::automation::{self as auto, Owner, Param};
    use arrange::Part as A;
    let mut a = with_windows(2)?;
    enter(&mut a, 1);
    run(&mut a, "view.arrange")?;
    let graph = |x: &Action| matches!(x, Action::Arrange(A::Strand(strands::Part::Graph(_))));
    assert_eq!(having(&mut a, graph), [false, false]);
    a.strand_show(Owner::Track(0), Param::Volume)?;
    assert_eq!(having(&mut a, graph), [true, true]);
    let points = |a: &Studio| {
        let all = auto::points(&a.now.session, Owner::Track(0), &Param::Volume);
        all.unwrap_or_default().len()
    };
    // The lane has the keys in the window where it was opened, and only there.
    enter(&mut a, 1);
    assert!(a.strands_ready(), "{}", a.status);
    enter(&mut a, 0);
    assert!(!a.strands_ready());
    let before = points(&a);
    press(&mut a, 1, "N")?;
    assert_eq!(points(&a), before + 1, "{}", a.status);
    // The same key means something else in the other window.
    enter(&mut a, 0);
    (a.arrange.focus, a.inspector.focus) = (true, false);
    let _ = press(&mut a, 0, "N");
    assert_eq!(points(&a), before + 1);
    // A click in the main window gives it the lane there, too.
    seen(&mut a);
    let n = a.window_hits(0).iter().find_map(|h| match h.action {
        Action::Arrange(A::Strand(p @ strands::Part::Name(_))) => Some((p, h.h)),
        _ => None,
    });
    let (n, high) = n.context("no lane")?;
    // On the line with the name. Below it are the buttons of the lane.
    let (x, y) = spot(&mut a, 0, Action::Arrange(A::Strand(n)));
    enter(&mut a, 0);
    a.window_press(x, y - high / 2. + 9.)?;
    a.window_release()?;
    enter(&mut a, 0);
    assert!(a.strands_ready());
    press(&mut a, 0, "Ctrl+A")?;
    press(&mut a, 0, "Delete")?;
    assert_eq!(points(&a), 0, "{}", a.status);
    // The list of settings opens in the window that asks.
    press(&mut a, 1, "Esc")?;
    press(&mut a, 1, "Alt+2")?;
    assert!(a.strand_choosing(), "{}", a.status);
    enter(&mut a, 0);
    assert!(!a.strand_choosing());
    // The lane of a control on a page elsewhere opens from its own window.
    press(&mut a, 1, "Esc")?;
    run(&mut a, "go.inserts")?;
    Ok(())
}

/// The pages of the sync line, of plug-ins and of events are kept by the
/// window that they were opened in.
#[test]
fn sync_plugins_and_events_are_pages_of_their_window() -> Result<()> {
    let mut a = with_windows(3)?;
    a.window_pane(1, 1);
    run(&mut a, "go.sync")?;
    a.window_pane(2, 0);
    run(&mut a, "go.sync-midi")?;
    seen(&mut a);
    let named = titles(&a);
    assert!(named[1].ends_with("Sync"), "{named:?}");
    assert!(named[2].contains("MIDI clock"), "{named:?}");
    enter(&mut a, 0);
    run(&mut a, "go.session")?;
    seen(&mut a);
    let now = titles(&a);
    assert!(now[0].ends_with("Session") && !a.sync.open, "{now:?}");
    assert_eq!(now[1..], named[1..]);
    enter(&mut a, 1);
    assert!(a.sync.open && !a.sync.midi);
    enter(&mut a, 2);
    assert!(a.sync.open && a.sync.midi);
    // Events are opened in one editor. The other one shows a waveform.
    let sound = |c: &session::Clip| !c.is_blank() && c.notes.is_none();
    let all = &a.now.session.tracks;
    let i = all.iter().position(|t| !t.takes_notes() && t.lane.clips.iter().any(sound));
    let i = i.context("no audio")?;
    enter(&mut a, 0);
    a.now.track = i;
    a.now.clip = a.now.session.tracks[i].lane.clips.iter().position(sound).unwrap();
    for w in [0, 1] {
        enter(&mut a, w);
        run(&mut a, "go.notes")?;
    }
    enter(&mut a, 1);
    a.arrange.focus = false;
    run(&mut a, "audio.events")?;
    assert!(a.events.open, "{}", a.status);
    seen(&mut a);
    enter(&mut a, 0);
    assert!(!a.events.open);
    let context = |a: &Studio| a.layers_below().first().copied();
    a.arrange.focus = false;
    assert_eq!(context(&a), Some(commands::Context::Audio));
    enter(&mut a, 1);
    assert_eq!(context(&a), Some(commands::Context::Events));

    // A profile remembers all of them.
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    for id in ["go.sync", "go.sync-midi"] {
        let mut a = start()?;
        a.windows_use("dual-edit")?;
        side_by_side(&mut a);
        seen(&mut a);
        a.window_pane(1, 1);
        run(&mut a, id)?;
        seen(&mut a);
        let kept = titles(&a);
        a.windows_keep();
        let a = start()?;
        assert_eq!(titles(&a), kept, "{id}");
    }
    Ok(())
}

/// So is the display system, in every profile, and changing where the windows
/// are does not take it away.
#[test]
fn the_display_system_is_a_page_of_its_window() -> Result<()> {
    let mut a = with_windows(3)?;
    a.window_pane(1, 1);
    run(&mut a, "go.display")?;
    seen(&mut a);
    let named = titles(&a);
    assert!(named[1].ends_with("Display system"), "{named:?}");
    enter(&mut a, 0);
    run(&mut a, "go.settings")?;
    seen(&mut a);
    let now = titles(&a);
    assert!(now[0].ends_with("Settings") && !a.prefs.display.open, "{now:?}");
    assert_eq!(now[1], named[1]);
    enter(&mut a, 1);
    assert!(a.prefs.display.open);
    assert_eq!(a.sheet(), Some(controls::Sheet::Display));
    // Another page there puts it away, there alone.
    run(&mut a, "go.sync")?;
    seen(&mut a);
    assert!(titles(&a)[1].ends_with("Sync") && !a.prefs.display.open);

    // A profile remembers it, also over the end of the program.
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    // As it does with the page about sync. A single window begins with its
    // devices, whatever was there.
    let mut back = 0;
    for profile in PROFILES {
        let again = |id: &str| -> Result<(Studio, Vec<String>, Vec<String>)> {
            let _ = std::fs::remove_file(&file);
            let mut a = start()?;
            a.windows_use(profile)?;
            side_by_side(&mut a);
            seen(&mut a);
            let w = a.window_ids().len() - 1;
            enter(&mut a, w);
            run(&mut a, id)?;
            seen(&mut a);
            let kept = titles(&a);
            a.windows_keep();
            let b = start()?;
            let now = titles(&b);
            Ok((b, kept, now))
        };
        let (_, was, now) = again("go.sync")?;
        let other = was == now;
        let (mut a, kept, now) = again("go.display")?;
        assert!(kept.iter().any(|t| t.contains("Display system")), "{profile}: {kept:?}");
        assert_eq!(now == kept, other, "{profile}: {now:?}");
        back += usize::from(other);
        if !other {
            run(&mut a, "go.display")?;
            seen(&mut a);
        }
        // The choice about fewer displays builds the windows again. Whoever
        // makes it there sees the page and what it says now.
        let at = |a: &Studio| {
            let n = a.window_ids().len();
            (0..n).find(|w| titles(a)[*w].contains("Display system"))
        };
        let w = at(&a).context("no page")?;
        enter(&mut a, w);
        a.refresh_tools(900.);
        let row = |a: &Studio| a.panel.tools.iter().position(|t| t.label == "Fewer displays");
        let k = row(&a).with_context(|| format!("{profile}: not on show"))?;
        a.adjust(k, 1)?;
        a.windows_settle();
        seen(&mut a);
        assert!(at(&a).is_some(), "{profile}: {:?}", titles(&a));
    }
    assert!(back >= 4, "{back} profiles remember it");
    Ok(())
}

/// A modulator that draws a curve, on this track.
pub(super) fn mover(a: &mut Studio, track: usize) -> Result<()> {
    use crate::audio::modulation::{Home, Kind, Modulator};
    let l = &mut a.now.session.tracks[track].lane;
    l.modulation.add(Modulator::new(Kind::Drawn, Home::Track))?;
    a.tidy();
    Ok(())
}
/// Open the curve window on the modulators page of a pane.
pub(super) fn curve(a: &mut Studio, w: usize, pane: usize, track: usize) -> Result<()> {
    a.window_pane(w, pane);
    a.now.track = track;
    a.action(Action::Tab(Tab::Tools(modulation::PAGE)))?;
    seen(a);
    run(a, "shape.edit")?;
    seen(a);
    assert!(a.drawing(), "{}", a.status);
    Ok(())
}
/// The same with the window for wavetables, for a modulator that reads one.
pub(super) fn bench(a: &mut Studio, w: usize, pane: usize, track: usize) -> Result<()> {
    a.window_pane(w, pane);
    a.now.track = track;
    a.action(Action::Tab(Tab::Tools(modulation::PAGE)))?;
    seen(a);
    run(a, "table.edit")?;
    seen(a);
    assert!(a.milling(), "{}", a.status);
    Ok(())
}
pub(super) fn scanner(a: &mut Studio, track: usize) -> Result<()> {
    use crate::audio::modulation::{Home, Kind, Modulator};
    let l = &mut a.now.session.tracks[track].lane;
    l.modulation.add(Modulator::new(Kind::Scan, Home::Track))?;
    a.tidy();
    Ok(())
}
/// The window for wavetables is there wherever it is opened, as the one for
/// drawn curves, and both can be open in windows of their own.
#[test]
fn the_wavetable_window_is_drawn_and_used_in_every_profile() -> Result<()> {
    use tables::{Face, Key, Part};
    for profile in PROFILES {
        let mut a = wide(4)?;
        scanner(&mut a, 0)?;
        a.windows_start(TWO.to_vec());
        a.windows_use(profile)?;
        side_by_side(&mut a);
        seen(&mut a);
        let count = a.window_ids().len();
        for w in 0..count {
            for pane in 0..a.windows.list[w].panes.len() {
                let what = format!("{profile}, window {w}, pane {pane}");
                bench(&mut a, w, pane, 0).with_context(|| what.clone())?;
                let mut want = vec![false; count];
                want[a.windows.focus] = true;
                let w = a.windows.focus;
                let on = |a: &mut Studio| having(a, |x| matches!(x, Action::Tables(_)));
                assert_eq!(on(&mut a), want, "{what}");
                let title = &titles(&a)[w];
                assert!(title.ends_with("Wavetable window"), "{what}: {title}");
                // A line is drawn through the wave where it stands.
                let hits = a.window_hits(w);
                let h = hits.iter().rfind(|h| h.action == Action::Tables(Part::Wave));
                let f = tables::Frame::of(*h.context(what.clone())?);
                a.window_press(f.x + 1., f.y + f.h / 4.)?;
                let id = a.window_ids()[w];
                a.window_motion(id, f.x + f.w - 1., f.y + f.h / 4.);
                a.window_release()?;
                seen(&mut a);
                let wave = a.tables_wave().context("No wave")?;
                // The middle stands at a half, all the way.
                assert!((wave[1000] - 0.5).abs() < 0.05, "{what}: {}", wave[1000]);
                press(&mut a, w, "Shift+Tab")?;
                seen(&mut a);
                assert_eq!(a.desk.bench.as_ref().unwrap().face, Face::Tables, "{what}");
                tap(&mut a, w, Action::Tables(Part::Do(Key::Close)))?;
                seen(&mut a);
                assert!(!on(&mut a).contains(&true) && !a.milling(), "{what}");
                a.action(Undo)?;
            }
        }
    }
    Ok(())
}
fn curves(a: &mut Studio) -> Vec<bool> {
    having(a, |x| matches!(x, Action::Curves(_)))
}
/// The curve window is there wherever it is opened: in a window with several
/// panes, on the tablet and on a small screen. It is drawn over the page, takes
/// the pointer and the keys, and closes again.
#[test]
fn the_curve_window_is_drawn_and_used_in_every_profile() -> Result<()> {
    use curves::{Key, Part};
    for profile in PROFILES {
        let mut a = wide(4)?;
        mover(&mut a, 0)?;
        a.windows_start(TWO.to_vec());
        a.windows_use(profile)?;
        side_by_side(&mut a);
        seen(&mut a);
        let count = a.window_ids().len();
        for w in 0..count {
            for pane in 0..a.windows.list[w].panes.len() {
                let what = format!("{profile}, window {w}, pane {pane}");
                curve(&mut a, w, pane, 0).with_context(|| what.clone())?;
                let mut want = vec![false; count];
                want[a.windows.focus] = true;
                let w = a.windows.focus;
                assert_eq!(curves(&mut a), want, "{what}");
                assert!(titles(&a)[w].ends_with("Curve window"), "{what}: {:?}", titles(&a));
                // A point is dragged where it was drawn.
                let shown = |a: &Studio| a.curves_shown().unwrap().0;
                let was = shown(&a);
                let hits = a.window_hits(w);
                let canvas = hits.iter().rfind(|h| h.action == Action::Curves(Part::Canvas));
                let frame = curves::Frame::of(*canvas.context(what.clone())?, was.low());
                let p = was.points[0];
                let (from, to) = (frame.spot(p.at, p.level), frame.spot(p.at, 0.3));
                a.window_press(from.0, from.1)?;
                let id = a.window_ids()[w];
                a.window_motion(id, to.0, to.1);
                a.window_release()?;
                seen(&mut a);
                assert!((shown(&a).points[0].level - 0.3).abs() < 0.13, "{what}");
                assert!(shown(&a) != was, "{what}");
                press(&mut a, w, "P")?;
                seen(&mut a);
                assert!(titles(&a)[w].ends_with("Pictures of curves"), "{what}");
                tap(&mut a, w, Action::Curves(Part::Do(Key::Close)))?;
                seen(&mut a);
                assert!(!curves(&mut a).contains(&true) && !a.drawing(), "{what}");
                a.action(Undo)?;
            }
        }
    }
    Ok(())
}
/// Every window has a curve of its own. An undo in one of them that takes the
/// curve of the other away closes that.
#[test]
fn two_windows_show_two_curves() -> Result<()> {
    use curves::Key;
    let mut a = with_windows(3)?;
    mover(&mut a, 0)?;
    mover(&mut a, 1)?;
    curve(&mut a, 0, 0, 0)?;
    a.curves_key(Key::Time(2))?;
    a.curves_key(Key::Side)?;
    a.curves_key(Key::Category(2))?;
    let of = |a: &Studio| {
        let b = a.desk.board.as_ref().unwrap();
        (b.goal, b.grid, b.sort, b.listing)
    };
    let first = of(&a);
    curve(&mut a, 1, 1, 1)?;
    a.curves_key(Key::Level(-1))?;
    let second = of(&a);
    assert!(first.0 != second.0 && first.1 != second.1 && first.2 != second.2);
    assert_eq!(curves(&mut a)[..2], [true, true]);
    let named = titles(&a);
    assert!(named[0].ends_with("Pictures of curves"), "{named:?}");
    assert!(named[1].ends_with("Curve window"), "{named:?}");
    // The keys change the curve of their own window.
    let lines = |a: &Studio| {
        let all = a.now.session.tracks[..2].iter();
        all.map(|t| format!("{:?}", t.lane.modulation.list)).collect::<Vec<_>>()
    };
    let was = lines(&a);
    press(&mut a, 1, "Up")?;
    assert!(lines(&a)[0] == was[0] && lines(&a)[1] != was[1]);
    enter(&mut a, 0);
    assert_eq!(of(&a), first);
    // Closed in one, it stays in the other.
    press(&mut a, 0, "Esc")?;
    assert_eq!(curves(&mut a)[..2], [false, true]);
    // What was chosen is still chosen when the next one opens there.
    curve(&mut a, 0, 0, 0)?;
    assert_eq!((of(&a).1, of(&a).2), (first.1, first.2));
    // The modulator of the second one goes, by an edit in the first.
    press(&mut a, 0, "Esc")?;
    a.arrange_change("Remove", |s| {
        s.tracks[1].lane.modulation.list.clear();
        Ok(())
    })?;
    seen(&mut a);
    assert_eq!(curves(&mut a)[..2], [false, false]);
    enter(&mut a, 1);
    assert!(!a.drawing());
    Ok(())
}
/// The grid and the sort of pictures are kept with a window and its profile,
/// also over the end of the program.
#[test]
fn a_profile_remembers_how_curves_are_drawn() -> Result<()> {
    use curves::Key;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        mover(&mut a, 0)?;
        a.load_settings(Some(file.clone()));
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    let of = |a: &Studio| {
        let b = a.desk.board.as_ref().unwrap();
        (b.grid, b.sort)
    };
    let mut a = start()?;
    curve(&mut a, 0, 0, 0)?;
    let plain = of(&a);
    assert!(!std::fs::read_to_string(&file).unwrap_or_default().contains("sketch"));
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    curve(&mut a, 1, 1, 0)?;
    a.curves_key(Key::Time(1))?;
    a.curves_key(Key::Level(2))?;
    a.curves_key(Key::Category(3))?;
    let kept = of(&a);
    assert!(kept.0 != plain.0 && kept.1 != plain.1);
    // Another profile in between has its own.
    a.windows_use("small")?;
    seen(&mut a);
    if !a.drawing() {
        curve(&mut a, 0, 0, 0)?;
    }
    press(&mut a, 0, "Esc")?;
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    enter(&mut a, 1);
    if !a.drawing() {
        curve(&mut a, 1, 1, 0)?;
    }
    assert_eq!(of(&a), kept);
    a.windows_keep();
    drop(a);
    let mut b = start()?;
    // The curve itself belongs to a project and is not open again.
    assert!(!curves(&mut b).contains(&true));
    curve(&mut b, 1, 1, 0)?;
    assert_eq!(of(&b), kept);
    Ok(())
}

/// One window shows what is in use, another one the device, and both stay that
/// way: beside each other, in every profile, and in the next run.
#[test]
fn every_window_remembers_its_part_of_the_audio_page() -> Result<()> {
    use wires::Face;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("settings.json");
    let start = || -> Result<Studio> {
        let mut a = wide(4)?;
        a.load_settings(Some(file.clone()));
        begin(&mut a, dir.path());
        a.windows_start(TWO.to_vec());
        side_by_side(&mut a);
        seen(&mut a);
        Ok(a)
    };
    let mut a = start()?;
    a.windows_use("dual-edit")?;
    side_by_side(&mut a);
    seen(&mut a);
    a.window_pane(1, 1);
    run(&mut a, "go.audio-used")?;
    seen(&mut a);
    assert!(titles(&a)[1].ends_with("Audio in use"), "{:?}", titles(&a));
    // The other pane shows another part, which does not turn the first one.
    a.window_pane(1, 0);
    run(&mut a, "go.audio-device")?;
    seen(&mut a);
    assert_eq!(a.wires_face(), Face::Device);
    let parts: Vec<_> = a.windows.others().filter_map(|o| o.listens()).collect();
    assert_eq!(parts, [(Face::Used, 0)]);
    a.window_pane(1, 1);
    assert_eq!(a.wires_face(), Face::Used);
    a.refresh_tools(740.);
    assert!(a.panel.tools.iter().any(|t| t.group == "Outputs in use"));
    a.windows_keep();
    drop(a);
    let mut b = start()?;
    b.window_pane(1, 1);
    seen(&mut b);
    assert_eq!(b.wires_face(), Face::Used);
    assert!(titles(&b)[1].ends_with("Audio in use"), "{:?}", titles(&b));

    // It is drawn in every layout there is.
    for profile in PROFILES {
        let mut a = wide(4)?;
        a.windows_start(TWO.to_vec());
        a.windows_use(profile)?;
        side_by_side(&mut a);
        seen(&mut a);
        run(&mut a, "go.audio-used")?;
        seen(&mut a);
        seen(&mut a);
        let told = titles(&a).join(", ");
        assert!(told.contains("Audio in use"), "{profile}: {told}");
        let rows = having(&mut a, |x| matches!(x, Tool(_)));
        assert!(rows.contains(&true), "{profile}");
    }
    // Every part has a name that is found again, and the first one that of old.
    for face in Face::ALL {
        let page = (Tab::Tools(0), Inset::Audio(face));
        let name = displays::page_name(page.0, page.1);
        assert_eq!(displays::page_of(&name), Some(page), "{name}");
    }
    assert_eq!(displays::page_of("audio"), Some((Tab::Tools(0), Inset::Audio(Face::Device))));
    Ok(())
}
