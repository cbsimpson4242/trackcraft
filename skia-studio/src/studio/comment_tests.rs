// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{shell_tests::*, *};
use super::*;
use inspector::Field;
use layout::Kind as Layout;

const WORDS: &str = "Größe naïve e\u{301}te 日本語 👩\u{200d}🎤 end";

fn field(text: &str) -> Writing {
    let w = Writing::plain(text.into());
    // Ten points for every letter.
    w.lines(100., &|t| {
        let (mut at, mut n) = (0, 0.);
        while at < t.len() {
            at = after(t, at);
            n += 10.;
        }
        n
    });
    w
}
fn project() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks.truncate(4);
    see(&mut a);
    Ok(a)
}
/// Write a comment on what has the focus, as a user does.
fn write(a: &mut Studio, text: &str) -> Result<()> {
    keys(a, "Ctrl+Alt+Q")?;
    assert!(a.commenting());
    see(a);
    keys(a, "Ctrl+A")?;
    a.type_text(text)?;
    keys(a, "Ctrl+Enter")?;
    assert!(!a.commenting(), "{}", a.status);
    see(a);
    Ok(())
}

#[test]
fn letters_are_whole_whatever_they_are_made_of() {
    let mut places = vec![0];
    while *places.last().unwrap() < WORDS.len() {
        places.push(after(WORDS, *places.last().unwrap()));
    }
    // An accent of its own and a joined symbol are parts of one letter.
    assert_eq!(places.len() - 1, 25);
    let mut back = vec![WORDS.len()];
    while *back.last().unwrap() > 0 {
        back.push(before(WORDS, *back.last().unwrap()));
    }
    back.reverse();
    assert_eq!(places, back);
    let mut at = 0;
    let mut words = vec![];
    while at < WORDS.len() {
        let to = word(WORDS, at, 1);
        words.push(&WORDS[at..to]);
        at = to;
    }
    assert_eq!(words[0], "Größe ");
    assert_eq!(words.concat(), WORDS);
}
#[test]
fn lines_break_behind_spaces_and_lose_nothing() {
    for (text, want) in [
        ("", vec![""]),
        ("one two three", vec!["one two ", "three"]),
        ("a\n\nb\n", vec!["a", "", "b", ""]),
        ("abcdefghijklmno", vec!["abcdefghij", "klmno"]),
    ] {
        let w = field(text);
        let lines = w.now().clone();
        let got: Vec<&str> = lines.iter().map(|l| &text[l.from..l.to]).collect();
        assert_eq!(got, want);
    }
}
#[test]
fn the_cursor_goes_everywhere_and_the_selection_with_it() {
    let mut w = field("one two three\nfour");
    w.go(Go::Whole(-1), false);
    assert_eq!(w.at, 0);
    w.go(Go::Edge(1), false);
    let end = w.at;
    assert!(end == 7 || end == 8, "{end}");
    w.go(Go::Line(1), false);
    w.go(Go::Line(1), false);
    assert_eq!(w.at, 18);
    w.go(Go::Word(-1), true);
    assert_eq!(w.selection(), (14, 18));
    assert!(w.insert("five", true));
    assert_eq!(w.text, "one two three\nfive");
    w.step_back(true);
    assert_eq!(
        (w.text.as_str(), w.selection()),
        ("one two three\nfour", (14, 18))
    );
    w.step_back(false);
    assert_eq!(w.text, "one two three\nfive");
    // No more than a comment holds, and it tells when that was too much.
    let long = "x".repeat(Info::LONGEST);
    assert!(!w.insert(&long, false) && !w.insert("y", true));
    assert_eq!(w.text.chars().count(), Info::LONGEST);
    w.step_back(true);
    assert!(w.text == "one two three\nfive");
}
#[test]
fn everything_can_be_commented_and_keeps_it() -> Result<()> {
    let mut a = project()?;
    let n = steps(&a);
    // A track, two clips, and the project, by the keys for what has the focus.
    a.pick_tracks(vec![1]);
    a.arrange.focus = true;
    a.arrange.on = arrange::On::Tracks;
    write(&mut a, "Double this\nwith a lower octave")?;
    assert_eq!(
        a.now.session.tracks[1].lane.comment,
        "Double this\nwith a lower octave"
    );
    a.arrange.on = arrange::On::Clips;
    a.pick_clips(vec![(1, 0), (2, 0)]);
    write(&mut a, WORDS)?;
    for i in [1, 2] {
        assert_eq!(a.now.session.tracks[i].lane.clips[0].comment, WORDS);
    }
    keys(&mut a, "Ctrl+Alt+Shift+Q")?;
    a.type_text("For the film")?;
    keys(&mut a, "Ctrl+Enter")?;
    assert_eq!(
        (a.now.session.info.comments.as_str(), steps(&a)),
        ("For the film", n + 3)
    );
    // A bus in the mixer, a marker, a slot and a scene.
    let bus = a.now.session.routing.add("Echo")?;
    a.comment_open(About::Bus(bus))?;
    a.type_text("Too long?")?;
    keys(&mut a, "Ctrl+Enter")?;
    a.now.session.cues.push(session::range::Flag {
        frame: 0,
        name: "Intro".into(),
        ..Default::default()
    });
    a.cursor = 0;
    a.comment_open(a.marker_here().context("no marker")?)?;
    assert!(a.desk.comment.as_ref().unwrap().title.contains("Intro"));
    a.type_text("Quieter")?;
    keys(&mut a, "Ctrl+Enter")?;
    a.now.session.set_slot(0, 0, Some(0))?;
    a.action(Tab(Tab::Tools(9)))?;
    a.arrange.focus = false;
    see(&mut a);
    a.now.track = 0;
    (a.live.slot, a.live.head) = (0, false);
    keys(&mut a, "Y")?;
    a.type_text("Drop")?;
    keys(&mut a, "Ctrl+Enter")?;
    a.live.head = true;
    keys(&mut a, "Y")?;
    a.type_text("Everybody")?;
    keys(&mut a, "Ctrl+Enter")?;
    see(&mut a);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("comments.tcs");
    a.now.session.save(&path, false)?;
    let s = Session::open(&path)?;
    assert_eq!(s.routing.bus(bus).unwrap().comment, "Too long?");
    assert_eq!(s.cues[0].comment, "Quieter");
    assert_eq!(s.tracks[0].lane.slot(0).unwrap().comment, "Drop");
    assert_eq!(s.scene(0).comment, "Everybody");
    assert_eq!(s.tracks[2].lane.clips[0].comment, WORDS);
    assert_eq!(s.info.comments, "For the film");
    Ok(())
}
#[test]
fn the_field_takes_ordinary_keys_and_shares_what_it_copies() -> Result<()> {
    let mut a = project()?;
    a.pick_tracks(vec![0]);
    a.inspector.focus = false;
    a.comment_open(About::Tracks(vec![0]))?;
    // Letters are text here, and Enter is a new line.
    a.type_text("cut me")?;
    see(&mut a);
    keys(&mut a, "Enter")?;
    a.type_text("M S ?")?;
    see(&mut a);
    keys(&mut a, "Ctrl+Home Ctrl+Shift+Right Ctrl+X")?;
    assert_eq!(a.desk.comment.as_ref().unwrap().text, "me\nM S ?");
    assert_eq!(a.lent().as_deref(), Some("cut "));
    assert_eq!(a.lent(), None);
    a.borrow_text("from elsewhere\r\n".into());
    keys(&mut a, "Ctrl+End Ctrl+V Ctrl+Z Ctrl+Y")?;
    let text = a.desk.comment.as_ref().unwrap().text.clone();
    assert!(text.starts_with("me\nM S ?from elsewhere"), "{text:?}");
    assert!(!text.contains('\r'));
    // The keys below did not hear any of it.
    assert!(!a.now.session.tracks[0].lane.mute && a.play.is_none());
    keys(&mut a, "Esc")?;
    assert!(!a.commenting() && a.now.session.tracks[0].lane.comment.is_empty());
    // With the pointer: a drag selects, and the buttons do what the keys do.
    a.comment_open(About::Tracks(vec![0]))?;
    a.type_text("some words")?;
    see(&mut a);
    let h = find(&a, Overlay(crate::bridge::Spot::Field));
    a.press(h.x + 1., h.y + PAD + 4.)?;
    a.motion(h.x + h.w - 2., h.y + PAD + 4.);
    a.release()?;
    let w = a.desk.comment.as_ref().unwrap();
    assert_eq!(w.selection(), (0, 10));
    a.type_text("x")?;
    see(&mut a);
    click(&mut a, Overlay(crate::bridge::Spot::Choice(0)))?;
    assert_eq!(a.now.session.tracks[0].lane.comment, "x");
    Ok(())
}
#[test]
fn the_inspector_shows_and_opens_comments() -> Result<()> {
    let mut a = project()?;
    a.now.session.tracks[0].lane.comment = "First line\nand more".into();
    a.pick_tracks(vec![0]);
    see(&mut a);
    let rows = &a.inspector.rows;
    let at = rows
        .iter()
        .position(|r| r.field == Field::Comment && r.section == "Track");
    let at = at.context("no row")?;
    assert!(rows[at].value.starts_with("First line"));
    (a.inspector.focus, a.arrange.focus, a.inspector.at) = (true, false, at);
    keys(&mut a, "Enter")?;
    assert!(a.commenting());
    assert_eq!(
        a.desk.comment.as_ref().unwrap().text,
        "First line\nand more"
    );
    // Every size and scale has room for the field.
    for size in [(1160, 740), (1440, 900)] {
        look(&mut a, size);
        assert!(a
            .hits
            .iter()
            .any(|h| h.action == Overlay(crate::bridge::Spot::Field)));
    }
    keys(&mut a, "Esc")?;
    // Hints beside the item change nothing about where it is pressed.
    a.layout_show(Layout::Mix)?;
    see(&mut a);
    Ok(())
}
