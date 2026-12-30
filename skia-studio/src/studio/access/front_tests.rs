// SPDX-License-Identifier: GPL-3.0-or-later
//! The start page, the templates, what is in a project that is not open, and
//! the forms over the pages, as a reader has them.
use super::*;
use std::time::{Duration, Instant};

/// Two projects and a template in a folder made for the test.
fn home() -> (tempfile::TempDir, Stage) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let mut song = Session::demo().unwrap();
    song.tracks.truncate(3);
    song.info.comments = "Slow, for strings".into();
    std::fs::create_dir_all(root.join("Templates")).unwrap();
    for name in ["Harbour.tcs", "Anvil.tcs", "Templates/Quartet.tcs"] {
        song.save(&root.join(name), false).unwrap();
    }
    let mut a = super::song();
    a.shelf.root = Some(root);
    (dir, Stage::new(a))
}
impl Stage {
    /// Until the folders were read, and somebody saw it.
    fn reads(&mut self) {
        let limit = Instant::now() + Duration::from_secs(60);
        while self.a.start_active() || self.a.stock_active() || self.a.browser.inside_reads() {
            assert!(Instant::now() < limit, "Timed out");
            std::thread::sleep(Duration::from_millis(2));
            look(&mut self.a, SIZES[0]);
        }
        self.settle();
    }
    /// The row of a list whose name begins like this.
    fn row(&mut self, list: &str, name: &str) -> Thing {
        let list = self.find("list", list);
        let mut all = self.all().into_iter();
        let is = |t: &Thing| t.parent == list.path && t.name.starts_with(name);
        all.find(is).unwrap_or_else(|| panic!("no {name}"))
    }
}

#[test]
fn the_start_page_and_what_it_lists_are_told() {
    let (_dir, mut s) = home();
    s.run("go.start");
    s.reads();
    let mut l = Look::default();
    l.at(&mut s.a, "the start page");
    l.end();
    // Nobody went to the project that was chosen once the folders were read.
    assert_eq!(s.focused().role, "entry");
    let row = s.row("Projects", "Harbour");
    assert!(row.name.contains("3 tracks"), "{}", row.name);
    assert!(row.about.contains("Slow, for strings"), "{}", row.about);
    s.row("New project", "Empty project");
    s.row("New project", "Quartet");
    // Typing searches, and the arrows say where they are.
    assert_eq!(s.types("anv"), ["insert: anv"]);
    let row = s.row("Projects", "Anvil");
    assert_eq!(s.find("list", "Projects").children, 1);
    // A reader opens one as a click does.
    s.act(&row, "activate");
    s.settle();
    assert_eq!(s.a.title, "Anvil", "{}", s.a.status);
    assert_eq!(s.a.now.session.tracks.len(), 3);
    assert!(!s.a.start_shown());
}

#[test]
fn the_page_of_templates_is_told_and_chooses_before_it_uses() {
    let (_dir, mut s) = home();
    s.run("go.templates");
    s.reads();
    let mut l = Look::default();
    l.at(&mut s.a, "the page of templates");
    l.end();
    s.row("New tracks begin like", "Audio track, plain");
    let row = s.row("Templates", "Quartet");
    s.act(&row, "activate");
    assert!(s.a.stock_shown() && s.a.stock.card().unwrap().name == "Quartet");
    s.act(&row, "activate");
    s.settle();
    assert!(!s.a.stock_shown(), "{}", s.a.status);
}

#[test]
fn a_form_over_the_page_is_read_and_filled_in() {
    let (_dir, mut s) = home();
    let said = s.run("track.new");
    assert!(said[0].starts_with("New track dialog: Kind"), "{said:?}");
    let d = s.find("dialog", "New track");
    assert!(d.is("modal"));
    let kind = s.find("spin button", "Kind");
    let was = s.value(&kind);
    s.act(&kind, "increment");
    assert_ne!(s.value(&kind), was);
    let plain = s.find("toggle button", "Plain");
    s.act(&plain, "activate");
    assert!(s.thing(&plain.path).is("pressed"));
    let b = s.find("push button", "Cancel");
    s.act(&b, "activate");
    assert!(s.a.desk.dialog.is_none());
    // Text in one of its fields.
    s.run("project.save-template");
    let field = s.find("entry", "Tags");
    let args = vec!["slow, ü".into()];
    let set = "org.a11y.atspi.EditableText";
    let m = s.call(&field.path, set, "SetTextContents", args);
    assert_eq!(m.body[0].switch(), Some(true), "{}", m.text(0));
    assert_eq!(s.text(&field), "slow, ü");
    let mut l = Look::default();
    l.at(&mut s.a, "a form");
    l.end();
}

#[test]
fn what_is_in_a_project_that_is_not_open_is_told() {
    let (dir, mut s) = home();
    let path = dir.path().canonicalize().unwrap().join("Harbour.tcs");
    s.a.inside_open(path).unwrap();
    s.reads();
    let mut l = Look::default();
    l.at(&mut s.a, "inside of a project");
    l.end();
    s.find("entry", "Search in this project");
    let list = s.find("list", "In Harbour");
    let rows: Vec<_> = s.all().into_iter().filter(|t| t.parent == list.path).collect();
    assert!(rows.len() > 3 && rows[0].name.contains("Tracks and folders"));
    // The first one chooses, the second brings it in.
    let tracks = s.a.now.session.tracks.len();
    let other = &rows[1];
    s.act(other, "activate");
    assert_eq!(s.a.now.session.tracks.len(), tracks);
    let row = s.thing(&other.path);
    assert!(row.is("selected"), "{row:?}");
}
