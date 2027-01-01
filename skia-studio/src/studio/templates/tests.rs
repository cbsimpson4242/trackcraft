// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of templates as a person uses it, in a folder made for the test.
use super::super::{shell_tests::*, *};
use super::{shelf, At, Key, Part};
use crate::bridge::Spot;
use std::{fs, time::Duration};

struct Home {
    dir: tempfile::TempDir,
    a: Studio,
}
impl Home {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let mut a = Studio::new(None)?;
        a.shelf.root = Some(dir.path().canonicalize()?);
        Ok(Self { dir, a })
    }
    fn files(&self, sub: &str) -> Vec<String> {
        let dir = self.dir.path().join("Templates").join(sub);
        let mut out: Vec<String> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }
    fn names(&self) -> Vec<&str> {
        self.a.stock.cards.iter().map(|t| &*t.name).collect()
    }
}
/// Until the folder was read, and a frame shows it.
fn settle(a: &mut Studio) -> Result<()> {
    let limit = Instant::now() + Duration::from_secs(60);
    see(a);
    while a.stock_active() {
        ensure!(Instant::now() < limit, "Timed out");
        std::thread::sleep(Duration::from_millis(2));
        see(a);
    }
    Ok(())
}
fn part(p: Part) -> Action {
    Action::Stock(p)
}

#[test]
fn a_template_is_made_with_a_choice_of_what_it_keeps() -> Result<()> {
    let mut h = Home::new()?;
    let whole = h.a.now.session.clone();
    let steps_before = steps(&h.a);
    keys(&mut h.a, "Alt+Shift+T")?;
    assert!(h.a.overlay() && h.a.typing());
    h.a.type_text("Band / live")?;
    keys(&mut h.a, "Tab")?;
    h.a.type_text("For two guitars")?;
    keys(&mut h.a, "Down")?;
    h.a.type_text("rock, live, Rock")?;
    // No audio, and no curves. The switches answer to more than one key.
    keys(&mut h.a, "Down Down Right Tab")?;
    h.a.type_text(" ")?;
    see(&mut h.a);
    keys(&mut h.a, "Enter")?;
    assert!(!h.a.overlay(), "{}", h.a.status);
    assert_eq!(steps(&h.a), steps_before, "the project was changed");
    assert_eq!(h.a.templates()[0].0, "Band  live");
    let path = h.a.templates()[0].1.clone();
    let s = Session::open(&path)?;
    assert_eq!(s.tracks.len(), whole.tracks.len());
    for (t, was) in s.tracks.iter().zip(&whole.tracks) {
        assert_eq!(t.lane.name, was.lane.name);
        assert_eq!(t.lane.sound, was.lane.sound);
        assert!(t.lane.automation.is_empty() && t.lane.clips.iter().all(|c| c.curves.is_empty()));
        if !was.takes_notes() {
            assert!(t.lane.clips.iter().all(|c| c.is_blank()), "{}", t.lane.name);
        }
    }
    h.a.open_stock()?;
    settle(&mut h.a)?;
    let t = &h.a.stock.cards[0];
    assert_eq!(t.about.text, "For two guitars");
    assert_eq!(t.about.tags, ["rock", "live"]);
    // Another of the same name is told about before it takes the place, and
    // the old one is not lost.
    let old = fs::read(&path)?;
    keys(&mut h.a, "Alt+N")?;
    h.a.type_text("Band  live")?;
    keys(&mut h.a, "Enter")?;
    let f = h.a.desk.dialog.as_ref().context("It is gone")?;
    assert!(f.sure && f.note.contains("trash"), "{}", f.note);
    // The last choice is remembered.
    assert!(f.on(3) && !f.on(4) && !f.on(5));
    assert!(fs::read(&path)? == old);
    keys(&mut h.a, "Enter")?;
    assert!(!h.a.overlay());
    assert_eq!(h.files("Trash"), ["Band  live.json", "Band  live.tcs"]);
    assert!(fs::read(h.dir.path().join("Templates/Trash/Band  live.tcs"))? == old);
    // Without a name nothing is made, and the form stays.
    keys(&mut h.a, "Alt+N Ctrl+Backspace")?;
    assert!(key(&mut h.a, "Enter").is_err() && h.a.overlay());
    keys(&mut h.a, "Esc")?;
    assert!(!h.a.overlay() && h.a.stock_shown());
    Ok(())
}

#[test]
fn templates_are_described_copied_deleted_and_brought_back() -> Result<()> {
    let mut h = Home::new()?;
    h.a.template_save("Band")?;
    h.a.template_save("Choir")?;
    h.a.open_stock()?;
    settle(&mut h.a)?;
    assert_eq!(h.names(), ["Band", "Choir"]);
    // The picture shows the tracks of the file.
    let t = h.a.stock.cards[0].sketch.clone().context("No picture")?;
    let names: Vec<&str> = t.lines.iter().map(|l| &*l.name).collect();
    let tracks: Vec<&str> =
        h.a.now
            .session
            .tracks
            .iter()
            .map(|t| &*t.lane.name)
            .collect();
    assert_eq!(names, tracks);
    assert!(t.lines.iter().any(|l| !l.clips.is_empty()));

    // Describe it, with the pointer.
    click(&mut h.a, part(Part::Card(1)))?;
    assert_eq!((h.a.stock.at, h.a.tab_count()), (At::Card(1), 1));
    keys(&mut h.a, "Alt+S")?;
    assert_eq!(h.a.template_base(), Some("Band"));
    see(&mut h.a);
    click(&mut h.a, part(Part::Do(Key::Edit)))?;
    see(&mut h.a);
    h.a.type_text("Ensemble")?;
    click(&mut h.a, Overlay(Spot::Row(1)))?;
    h.a.type_text("Six voices")?;
    click(&mut h.a, Overlay(Spot::Row(2)))?;
    h.a.type_text("vocal")?;
    see(&mut h.a);
    click(&mut h.a, Overlay(Spot::Choice(0)))?;
    settle(&mut h.a)?;
    assert_eq!(h.files(""), ["Choir.tcs", "Ensemble.json", "Ensemble.tcs"]);
    // New projects still begin with it, and the keys are still on it.
    assert_eq!(h.a.template_base(), Some("Ensemble"));
    assert_eq!(h.a.stock.card().map(|t| &*t.name), Some("Ensemble"));
    // A name that is taken is refused, and the form stays open.
    keys(&mut h.a, "Alt+E")?;
    h.a.type_text("Choir")?;
    assert!(key(&mut h.a, "Enter").is_err());
    assert!(h.a.overlay());
    keys(&mut h.a, "Esc")?;

    // Search reads names, descriptions and tags.
    for (text, found) in [("voices", 1), ("VOCAL six", 1), ("choir", 1), ("zebra", 0)] {
        h.a.type_text(text)?;
        assert_eq!(h.names().len(), found, "{text}");
        keys(&mut h.a, "Esc")?;
    }
    assert!(h.a.stock_shown());

    h.a.type_text("vocal")?;
    keys(&mut h.a, "Alt+D")?;
    settle(&mut h.a)?;
    assert_eq!(h.names(), ["Ensemble", "Ensemble 2"]);
    assert_eq!(h.a.stock.cards[1].about, h.a.stock.cards[0].about);
    // Deleting asks. The first answer is to do it, Esc keeps it.
    keys(&mut h.a, "Up Alt+Delete Esc")?;
    keys(&mut h.a, "Home Right")?;
    assert_eq!(h.a.stock.card().map(|t| &*t.name), Some("Ensemble"));
    keys(&mut h.a, "Alt+Delete Enter")?;
    settle(&mut h.a)?;
    assert_eq!(
        h.a.template_base(),
        None,
        "new projects begin with a deleted one"
    );
    assert_eq!(h.files("Trash"), ["Ensemble.json", "Ensemble.tcs"]);
    keys(&mut h.a, "Esc Tab Tab")?;
    assert_eq!(h.a.stock.at, At::Gone(0));
    keys(&mut h.a, "Alt+Z")?;
    settle(&mut h.a)?;
    assert_eq!(h.names(), ["Choir", "Ensemble", "Ensemble 2"]);
    assert_eq!(h.a.stock.cards[1].about.text, "Six voices");

    // Only the user empties the trash, and what is no template stays there.
    keys(&mut h.a, "Alt+Delete Enter")?;
    settle(&mut h.a)?;
    fs::write(h.dir.path().join("Templates/Trash/letter.txt"), "mine")?;
    keys(&mut h.a, "Alt+Shift+Delete Enter")?;
    assert_eq!(h.files("Trash").len(), 3, "Enter alone deleted something");
    keys(&mut h.a, "Alt+Shift+Delete Left Enter")?;
    settle(&mut h.a)?;
    assert_eq!(h.files("Trash"), ["letter.txt"]);
    assert_eq!(h.names(), ["Choir", "Ensemble 2"]);
    assert!(h.a.stock_key(Key::Empty).is_err());
    Ok(())
}

#[test]
fn a_project_begins_from_the_page_and_leaves_the_template_alone() -> Result<()> {
    let mut h = Home::new()?;
    let (usual, other) = (h.a.now.session.chosen, session::Rate::ALL[3]);
    h.a.project_rate(other)?;
    h.a.template_save("Band")?;
    let file = fs::read(&h.a.templates()[0].1)?;
    h.a.action(Mute(0))?;
    h.a.tab = Tab::Mixer;
    keys(&mut h.a, "Ctrl+K")?;
    h.a.type_text("templates page")?;
    keys(&mut h.a, "Enter")?;
    settle(&mut h.a)?;
    assert!(h.a.stock_shown());
    // Nothing behind the page is edited, and Esc goes back.
    keys(&mut h.a, "Ctrl+D Esc")?;
    assert_eq!(h.a.tab, Tab::Mixer);
    h.a.open_stock()?;
    settle(&mut h.a)?;
    keys(&mut h.a, "Right Enter")?;
    assert_eq!((h.a.title.as_str(), h.a.tab_count()), ("Untitled", 2));
    assert!(!h.a.stock_shown() && !h.a.now.session.tracks.is_empty());
    // It works at the rate of the template, and an empty one at the usual.
    assert_eq!(h.a.now.session.chosen, other);
    h.a.open_stock()?;
    settle(&mut h.a)?;
    keys(&mut h.a, "Right")?;
    see(&mut h.a);
    click(&mut h.a, part(Part::Card(0)))?;
    see(&mut h.a);
    click(&mut h.a, part(Part::Do(Key::Use)))?;
    assert!(h.a.now.session.tracks.is_empty());
    assert_eq!(h.a.now.session.chosen, usual);
    assert!(fs::read(&h.a.templates()[0].1)? == file);
    Ok(())
}

#[test]
fn the_page_and_its_forms_fit_in_every_look() -> Result<()> {
    let mut h = Home::new()?;
    for n in 0..15 {
        h.a.template_save(&format!("A template with quite a long name {n}"))?;
    }
    for t in h.a.templates().iter().take(12) {
        shelf::About {
            text: "A description that has more to say than there is room for on a card".into(),
            tags: vec!["one".into(), "another".into(), "and a third one".into()],
            ..Default::default()
        }
        .write(&t.1)?;
        if t.0.ends_with('1') {
            shelf::discard(&t.1)?;
        }
    }
    fs::write(h.dir.path().join("Templates/broken.tcs"), "not a project")?;
    h.a.open_stock()?;
    settle(&mut h.a)?;
    assert!(h.a.stock.cards[0].trouble.is_empty() == h.a.stock.cards[0].sketch.is_some());
    everywhere(&mut h.a, |hits, _| {
        let cards = hits
            .iter()
            .filter(|h| matches!(h.action, Action::Stock(Part::Card(_))));
        assert!(cards.count() >= 8);
    })?;
    // The keys keep the chosen one in view.
    let last = h.a.stock.cards.len();
    for (k, n) in [("End", last), ("Home", 0)] {
        key(&mut h.a, k)?;
        see(&mut h.a);
        assert_eq!(h.a.stock.at, At::Card(n));
        find(&h.a, part(h.a.stock_spot()));
    }
    keys(&mut h.a, "Right Alt+E")?;
    everywhere(&mut h.a, |hits, _| {
        let fields = hits
            .iter()
            .filter(|h| matches!(h.action, Overlay(Spot::Row(_))));
        assert_eq!(fields.count(), 3);
    })?;
    keys(&mut h.a, "Esc Alt+N")?;
    everywhere(&mut h.a, |_, _| {})
}
