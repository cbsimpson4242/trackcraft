// SPDX-License-Identifier: GPL-3.0-or-later
//! The start page as a person uses it, in folders made for the test.
use super::super::{shell_tests::*, *};
use super::{At, Key, Part};
use crate::{
    paint::{self, audit},
    session::Bpm,
    theme::{self, Theme},
    workspace,
};
use skia_safe::surfaces;
use std::{fs, time::Duration};

struct Home {
    dir: tempfile::TempDir,
    a: Studio,
}
impl Home {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }
    /// A project in a file, and when it was changed, in minutes.
    fn put(&self, name: &str, tracks: usize, comment: &str, minute: u64) -> Result<PathBuf> {
        let mut s = Session::demo()?;
        s.tracks.truncate(tracks);
        s.bpm = Bpm::near(100. + tracks as f64);
        s.info.comments = comment.into();
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap())?;
        s.save(&path, true)?;
        dated(&path, minute)?;
        Ok(path)
    }
    fn names(&self) -> Vec<String> {
        self.a.front.rows.iter().map(|f| f.name()).collect()
    }
    fn chosen(&self) -> String {
        self.a.start_row().map(|f| f.name()).unwrap_or_default()
    }
}
fn dated(path: &Path, minute: u64) -> Result<()> {
    let at = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + minute * 60);
    Ok(fs::File::options()
        .write(true)
        .open(path)?
        .set_modified(at)?)
}
fn home_of() -> Result<Home> {
    let dir = tempfile::tempdir()?;
    let mut a = Studio::new(None)?;
    a.shelf.root = Some(dir.path().canonicalize()?);
    Ok(Home { dir, a })
}
/// Three projects, the newest first, and the page is open.
fn three() -> Result<Home> {
    let mut h = home_of()?;
    h.put("Songs/Harbour.tcs", 3, "Slow, for strings", 30)?;
    h.put("Songs/old/Anvil.tcs", 2, "Needs a bridge", 20)?;
    h.put("Live/Midnight.tcs", 4, "", 10)?;
    h.a.open_start()?;
    settle(&mut h.a)?;
    Ok(h)
}
/// Until the folders were looked through, and a frame shows it.
fn settle(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(60);
    see(a);
    while a.start_active() {
        ensure!(Instant::now() < limit, "Timed out");
        std::thread::sleep(Duration::from_millis(2));
        see(a);
    }
    Ok(())
}
fn part(p: Part) -> Action {
    Action::Start(p)
}

#[test]
fn projects_are_searched_sorted_and_opened() -> Result<()> {
    let mut h = three()?;
    assert_eq!(h.names(), ["Harbour", "Anvil", "Midnight"]);
    assert_eq!(h.chosen(), "Harbour");
    // Sorted by name, and remembered as a setting.
    keys(&mut h.a, "Alt+O")?;
    assert_eq!(h.names(), ["Anvil", "Harbour", "Midnight"]);
    assert_eq!(h.chosen(), "Harbour");
    keys(&mut h.a, "Alt+O")?;
    // Names, folders and comments are searched, each word for itself.
    for (text, found) in [
        ("harb", vec!["Harbour"]),
        ("live", vec!["Midnight"]),
        ("BRIDGE songs", vec!["Anvil"]),
        ("strings bridge", vec![]),
    ] {
        h.a.type_text(text)?;
        see(&mut h.a);
        assert_eq!(h.names(), found, "{text}");
        assert_eq!((h.a.front.known, h.a.start_shown()), (3, true));
        keys(&mut h.a, "Esc")?;
    }
    h.a.type_text("mig")?;
    keys(&mut h.a, "Backspace")?;
    assert_eq!((h.a.front.text.as_str(), h.names().len()), ("mi", 1));
    keys(&mut h.a, "Ctrl+Backspace")?;
    // Down to the last one and into it. The untouched demo makes room.
    keys(&mut h.a, "Down Down Enter")?;
    assert_eq!((h.a.title.as_str(), h.a.tab_count()), ("Midnight", 1));
    assert!(!h.a.start_shown() && h.a.now.session.tracks.len() == 4);
    // Another goes into a tab of its own, with the pointer.
    keys(&mut h.a, "Ctrl+Shift+S")?;
    keys(&mut h.a, "Esc")?;
    h.a.open_start()?;
    settle(&mut h.a)?;
    click(&mut h.a, part(Part::Row(1)))?;
    assert_eq!((h.a.title.as_str(), h.a.tab_count()), ("Anvil", 2));
    // One that is open is shown, not opened again.
    h.a.open_start()?;
    settle(&mut h.a)?;
    let open = h.a.front.rows.iter().filter(|f| h.a.start_is_open(f));
    assert_eq!(open.count(), 2);
    let n = h.names().iter().position(|n| n == "Anvil").unwrap();
    click(&mut h.a, part(Part::Row(n as u16)))?;
    assert_eq!((h.a.title.as_str(), h.a.tab_count()), ("Anvil", 2));
    assert!(!h.a.start_shown());
    Ok(())
}

#[test]
fn letters_and_edit_keys_never_reach_the_project_behind_it() -> Result<()> {
    let mut h = three()?;
    let (id, tracks) = (h.a.now.id, h.a.now.session.tracks.len());
    for text in ["d", "m", " ", "s", "1"] {
        h.a.type_text(text)?;
    }
    assert_eq!(h.a.front.text, "dm s1");
    for k in ["Delete", "Ctrl+D", "Ctrl+X", "Ctrl+V", "Alt+Down"] {
        // Those that do nothing here may say so.
        let _ = keys(&mut h.a, k);
        assert!(h.a.now.id == id, "{k}");
    }
    assert_eq!(h.a.now.session.tracks.len(), tracks);
    // Escape clears, then leaves to the page that was there before.
    h.a.start_leave()?;
    h.a.action(Action::Tab(Tab::Notes))?;
    h.a.open_start()?;
    h.a.type_text("x")?;
    keys(&mut h.a, "Esc")?;
    assert!(h.a.start_shown() && h.a.front.text.is_empty());
    keys(&mut h.a, "Esc")?;
    assert!(!h.a.start_shown() && h.a.tab == Tab::Notes);
    // The house in front of the tabs opens it as well.
    let house = Action::Command(commands::index("go.start") as u16);
    click(&mut h.a, house)?;
    assert!(h.a.start_shown());
    Ok(())
}

#[test]
fn projects_are_pinned_taken_off_and_listed_again() -> Result<()> {
    let mut h = three()?;
    let files: Vec<_> = h.a.front.rows.iter().map(|f| f.path.clone()).collect();
    let before: Vec<_> = files.iter().map(|f| fs::read(f).unwrap()).collect();
    keys(&mut h.a, "End Alt+P")?;
    assert_eq!(h.names(), ["Midnight", "Harbour", "Anvil"]);
    // The keys stay on it.
    assert_eq!((h.chosen().as_str(), h.a.front.pinned), ("Midnight", 1));
    click(&mut h.a, part(Part::Pin(2)))?;
    assert_eq!(h.names(), ["Anvil", "Midnight", "Harbour"]);
    click(&mut h.a, part(Part::Pin(0)))?;
    assert_eq!(h.names(), ["Midnight", "Harbour", "Anvil"]);
    // Off the list. The files stay as they are, whichever way.
    click(&mut h.a, part(Part::Remove(1)))?;
    keys(&mut h.a, "Home Alt+Delete")?;
    assert_eq!(h.names(), ["Anvil"]);
    h.a.start_look();
    settle(&mut h.a)?;
    assert_eq!(h.names(), ["Anvil"]);
    let after: Vec<_> = files.iter().map(|f| fs::read(f).unwrap()).collect();
    assert!(before == after);
    // Opening one from somewhere else lists it again.
    h.a.open_project(&files[0])?;
    h.a.open_start()?;
    settle(&mut h.a)?;
    assert_eq!(h.names(), ["Harbour", "Anvil"]);
    click(&mut h.a, part(Part::Do(Key::Restore)))?;
    assert_eq!(h.names().len(), 3);
    assert!(keys(&mut h.a, "Alt+Z").is_err() || h.a.start_hidden() == 0);
    Ok(())
}

#[test]
fn a_project_that_was_moved_is_found_again() -> Result<()> {
    let mut h = three()?;
    let was = h.path("Songs/Harbour.tcs");
    keys(&mut h.a, "Home Alt+P")?;
    h.a.open_project(&was)?;
    h.a.open_project(&h.path("Live/Midnight.tcs"))?;
    // One of the same name turns up in the folders: it is offered.
    let to = h.path("Elsewhere/Harbour.tcs");
    fs::create_dir_all(to.parent().unwrap())?;
    fs::rename(&was, &to)?;
    h.a.open_start()?;
    settle(&mut h.a)?;
    let gone = h.a.front.rows.iter().position(|f| f.gone).unwrap();
    assert_eq!((gone, h.a.front.rows[0].path == was), (0, true));
    click(&mut h.a, part(Part::Find(0)))?;
    let ask = h.a.desk.ask.as_ref().context("nothing was asked")?;
    assert!(ask.lines[1].contains("Elsewhere"), "{:?}", ask.lines);
    keys(&mut h.a, "Enter")?;
    settle(&mut h.a)?;
    assert!(h.a.front.rows.iter().all(|f| !f.gone));
    assert_eq!(h.a.front.rows[0].path, to);
    assert!(h.a.shelf.settings.recent.contains(&to));
    assert!(!h.a.shelf.settings.recent.contains(&was));
    assert_eq!(h.a.shelf.settings.pinned, vec![to.clone()]);

    // Under another name, outside the folders: the user points at it.
    let away = tempfile::tempdir()?;
    let far = away.path().canonicalize()?.join("Port.tcs");
    fs::rename(&to, &far)?;
    h.a.start_look();
    settle(&mut h.a)?;
    assert!(h.a.front.rows[0].gone);
    // Enter looks for it, as there is nothing to open.
    keys(&mut h.a, "Home Enter")?;
    assert!(h.a.panel.browser.is_some() && !h.a.start_shown());
    // What is no project is refused, and the search for it goes on.
    let note = far.with_file_name("note.txt");
    fs::write(&note, "text")?;
    assert!(h.a.start_moved(&to, &note).is_err());
    let broken = far.with_file_name("broken.tcs");
    fs::write(&broken, "TCSTUD03")?;
    assert!(h.a.start_moved(&to, &broken).is_err());
    h.a.files_find(far.parent().unwrap().into(), Some(to.clone()))?;
    see(&mut h.a);
    let row = h.a.panel.tools.iter().position(|t| {
        let text = format!("{} {}", t.label, t.value);
        text.contains("Port")
    });
    click(
        &mut h.a,
        Action::Tool(row.context("the file is not listed")?),
    )?;
    settle(&mut h.a)?;
    assert!(h.a.start_shown());
    assert_eq!(
        (h.a.front.rows[0].path == far, h.chosen()),
        (true, "Port".into())
    );
    keys(&mut h.a, "Enter")?;
    assert_eq!(h.a.title, "Port");
    Ok(())
}

#[test]
fn templates_and_unsaved_work_have_cards() -> Result<()> {
    let mut h = three()?;
    h.a.now.session.bpm = Bpm::whole(77);
    h.a.template_save("Band")?;
    let mut lost = Session::demo()?;
    lost.bpm = Bpm::whole(66);
    let kept = |h: &Home, name: &str, minute| -> Result<PathBuf> {
        let p = h.path(&format!(
            "Recovery/Skia-{}-{name}.tcs",
            1_700_000_000 + minute
        ));
        fs::create_dir_all(p.parent().unwrap())?;
        lost.save(&p, true)?;
        dated(&p, minute)?;
        Ok(p)
    };
    kept(&h, "Sketch", 1)?;
    let last = kept(&h, "Sketch", 2)?;
    // This one was saved after the copy, and that one was not.
    kept(&h, "Harbour", 5)?;
    kept(&h, "Midnight", 40)?;
    h.a.open_start()?;
    settle(&mut h.a)?;
    // Copies and templates are not in the list of projects.
    assert_eq!(
        (h.names().len(), h.a.front.cards.clone()),
        (3, vec!["Band".into()])
    );
    let copies: Vec<_> = h.a.front.copies.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(copies, ["Midnight", "Sketch"]);
    assert_eq!(h.a.front.copies[1].path, last);
    // All of it with the keys: projects, copies, templates and back.
    keys(&mut h.a, "Up")?;
    assert_eq!(h.a.front.at, Some(At::Copy(0)));
    keys(&mut h.a, "Right Right")?;
    assert_eq!(h.a.front.at, Some(At::Copy(1)));
    keys(&mut h.a, "Up Right Right")?;
    assert_eq!(h.a.front.at, Some(At::New(1)));
    keys(&mut h.a, "Tab Tab Tab Tab Right Enter")?;
    assert_eq!(
        (h.a.title.as_str(), h.a.now.session.bpm),
        ("Sketch", 66.into())
    );
    assert!(h.a.dirty() && h.a.file.is_none());
    h.a.open_start()?;
    settle(&mut h.a)?;
    // A search finds templates, too.
    h.a.type_text("ban")?;
    keys(&mut h.a, "Enter")?;
    assert_eq!(
        (h.a.title.as_str(), h.a.now.session.bpm),
        ("Untitled", 77.into())
    );
    h.a.open_start()?;
    settle(&mut h.a)?;
    click(&mut h.a, part(Part::New(0)))?;
    assert!(h.a.now.session.tracks.is_empty() && !h.a.start_shown());
    Ok(())
}

#[test]
fn it_greets_whoever_starts_without_a_project() -> Result<()> {
    let h = home_of()?;
    let config = h.path("config/projects.json");
    let one = h.put("One.tcs", 1, "", 1)?;
    // They are large, and the stack of a test is not.
    let begin = |fresh: bool, file: Option<&Path>| -> Result<Box<Studio>> {
        let mut a = Box::new(Studio::new(file)?);
        a.shelf.root = Some(h.path(""));
        a.open_shelf(Some(config.clone()), fresh);
        Ok(a)
    };
    let mut a = begin(true, None)?;
    settle(&mut a)?;
    assert!(a.start_shown() && a.front.rows.len() == 1);
    // Not with a project, and not when the last ones come back.
    assert!(!begin(false, Some(&one))?.start_shown());
    a.open_project(&one)?;
    a.toggle_reopen()?;
    assert!(a.quit()?);
    let mut b = begin(true, None)?;
    assert!(!b.start_shown() && b.title == "One");
    b.toggle_reopen()?;
    b.start_toggle();
    let mut c = begin(true, None)?;
    assert!(!c.start_shown());
    c.start_toggle();
    assert!(begin(true, None)?.start_shown());
    Ok(())
}

#[test]
fn folders_are_a_setting() -> Result<()> {
    let mut h = three()?;
    let other = tempfile::tempdir()?;
    let far = other.path().canonicalize()?;
    fs::copy(h.path("Live/Midnight.tcs"), far.join("Far.tcs"))?;
    keys(&mut h.a, "Alt+A")?;
    h.a.type_text(&far.to_string_lossy())?;
    keys(&mut h.a, "Enter")?;
    settle(&mut h.a)?;
    assert!(h.names().contains(&"Far".into()) && h.names().len() == 4);
    assert!(h.a.start_add_folder(&far.to_string_lossy()).is_err());
    assert!(h.a.start_add_folder("/no/such/folder").is_err());
    h.a.start_drop_folder()?;
    settle(&mut h.a)?;
    assert_eq!(h.names().len(), 3);
    h.a.start_drop_folder()?;
    settle(&mut h.a)?;
    assert!(h.names().is_empty() && h.a.start_drop_folder().is_err());
    // The settings come back, and what is not a whole path does not.
    let s = Settings_::read(&mut h)?;
    assert_eq!(s.folders, Some(vec![]));
    Ok(())
}
/// The settings of the start page, written and read.
struct Settings_ {
    folders: Option<Vec<PathBuf>>,
}
impl Settings_ {
    fn read(h: &mut Home) -> Result<Self> {
        let text = serde_json::to_vec(&h.a.shelf.settings)?;
        let s: projects::Settings = serde_json::from_slice(&text)?;
        Ok(Self { folders: s.folders })
    }
}

#[test]
fn hundreds_of_projects_never_hold_up_the_window() -> Result<()> {
    let mut h = home_of()?;
    let first = h.put("Many/0.tcs", 2, "", 0)?;
    for n in 1..600u64 {
        let p = h.path(&format!("Many/{}/{n}.tcs", n % 25));
        fs::create_dir_all(p.parent().unwrap())?;
        fs::copy(&first, &p)?;
    }
    let begun = Instant::now();
    h.a.open_start()?;
    // It opens at once, whatever there is to read. The scan has a thread.
    let opened = begun.elapsed();
    assert!(opened < Duration::from_millis(500), "{opened:?}");
    settle(&mut h.a)?;
    assert_eq!(h.a.front.rows.len(), 600);
    assert!(begun.elapsed() < Duration::from_secs(40));
    // The end of the list is reached by key and wheel, and stays in view.
    keys(&mut h.a, "End")?;
    see(&mut h.a);
    let room = h.a.front.room.get();
    assert_eq!(h.a.front.top + room, 600);
    find(&h.a, part(Part::Row(room as u16 - 1)));
    let on = middle(find(&h.a, part(Part::Row(3))));
    assert!(h.a.start_wheel(on.0, on.1, 1.));
    assert_eq!(h.a.front.top + room, 597);
    key(&mut h.a, "Page Up")?;
    key(&mut h.a, "Page Up")?;
    see(&mut h.a);
    assert_eq!(h.a.front.at, Some(At::Row(599 - 2 * room)));
    Ok(())
}

/// Everything lies in the window, is clear to read, and has a use, at the
/// smallest size, at other scales and in every theme.
#[test]
fn it_fits_the_smallest_window_in_every_theme() -> Result<()> {
    let mut h = three()?;
    let long = "A very long name for a project that somebody saved without much thought about it";
    h.put(
        &format!("Deep/er/and/deeper/still/{long}.tcs"),
        1,
        &"word ".repeat(80),
        50,
    )?;
    let lost = h.put("Gone.tcs", 1, "", 5)?;
    h.a.open_project(&lost)?;
    fs::remove_file(&lost)?;
    fs::write(h.path("Broken.tcs"), "TCSTUD03")?;
    for n in 0..9 {
        h.a.template_save(&format!("Template with quite a long name {n}"))?;
    }
    let copy = h.path("Recovery/Skia-1700000000-Sketch.tcs");
    fs::create_dir_all(copy.parent().unwrap())?;
    fs::copy(h.path("Live/Midnight.tcs"), &copy)?;
    h.a.open_start()?;
    settle(&mut h.a)?;
    let fonts = fonts();
    for (theme, contrast) in Theme::ALL.iter().flat_map(|t| [(*t, 0), (*t, 3)]) {
        h.a.dress(theme, contrast);
        for (w, tall, scale) in [
            (1160f32, 740f32, 1f32),
            (1440., 900., 1.),
            (1160., 740., 1.25),
            (1160., 740., 2.),
        ] {
            h.a.tick()?;
            h.a.refresh_tools(tall);
            let size = ((w * scale) as i32, (tall * scale) as i32);
            let mut surface = surfaces::raster_n32_premul(size).unwrap();
            surface.canvas().scale((scale, scale));
            let mut hits = vec![];
            audit::begin();
            workspace::draw(
                &mut paint::Draw {
                    canvas: surface.canvas(),
                    fonts: &fonts,
                    hits: &mut hits,
                    sx: scale,
                    sy: scale,
                },
                &h.a.view(),
                w,
                tall,
            );
            for (text, color, r) in audit::end() {
                let need = if theme == Theme::HighContrast {
                    7.
                } else {
                    4.5
                };
                assert!(
                    color == theme::FAINT || r >= need,
                    "{r:.2} {theme:?} {contrast} {scale}: {text}"
                );
            }
            let mine: Vec<_> = hits
                .iter()
                .filter(|h| matches!(h.action, Action::Start(_)))
                .collect();
            for h in &mine {
                assert!(
                    h.x >= 0. && h.y >= 0. && h.x + h.w <= w && h.y + h.h <= tall,
                    "{:?} is outside at {w}x{tall}",
                    h.action
                );
            }
            let rows = mine
                .iter()
                .filter(|h| matches!(h.action, Action::Start(Part::Row(_))));
            assert_eq!(rows.count(), 6);
        }
    }
    Ok(())
}
