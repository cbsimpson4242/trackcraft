// SPDX-License-Identifier: GPL-3.0-or-later
//! The curve window over an arrangement of clips and automation lanes, and
//! drawn curves beside automation curves, clips and plug-in presets in the
//! library.
use super::*;
use crate::audio::automation::{self as auto, Param, Point, Shape};
use commands::Context as At;
use session::{clips::Looping, preset::Preset};

const FIRST: Owner = Owner::Track(0);

/// A track of clips that repeat, with a lane that has the keys, and a
/// modulator that draws a curve.
fn arranged(dir: &Path) -> Result<Studio> {
    let mut a = open(dir)?;
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = (0..4u32)
        .map(|i| session::Note {
            tick: i * 480,
            key: 50 + i as u8,
            len: 300,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let voice = session::Voice::Saw;
    a.now.session.tracks = vec![session::sequence_track("Keys".into(), seq, voice, 0, &[])?];
    a.tidy();
    a.now.track = 0;
    a.arrange_change("Clips", |s| {
        s.loop_clips(&[(0, 0)], Looping::Shown)?;
        s.resize_clips(&[(0, 0)], false, 96_000)?;
        s.duplicate_clips(&[(0, 0)], true)?;
        let line = vec![Point::new(0, 0.2, Shape::Linear), Point::new(96_000, 0.8, Shape::Linear)];
        auto::store(s, FIRST, &Param::Gain, line)
    })?;
    with_mover(&mut a, Mover::Drawn)?;
    a.strand_show(FIRST, Param::Gain)?;
    see(&mut a);
    Ok(a)
}
/// Give the keys to the lane, wherever they are.
fn to_lane(a: &mut Studio) -> Result<()> {
    a.arrange.focus = true;
    a.arrange.strands.focus = false;
    see(a);
    key(a, "Alt+1")?;
    see(a);
    assert_eq!(a.layers()[0], At::Strands);
    Ok(())
}
fn automation(a: &Studio) -> Vec<Point> {
    auto::points(&a.now.session, FIRST, &Param::Gain).unwrap()
}

/// Both have points, keys to move them and the same letters. Whichever has the
/// keys changes its own curve and never the other one.
#[test]
fn the_window_and_the_lane_below_it_each_keep_their_points() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = arranged(dir.path())?;
    to_lane(&mut a)?;
    let (line, clips) = (automation(&a), a.now.session.tracks[0].lane.clips.clone());
    a.perform(commands::index("shape.edit"))?;
    see(&mut a);
    assert!(a.drawing());
    assert_eq!(a.layers(), [At::Board, At::Global]);
    let first = drawing(&a);
    for k in ["Home", "Up", "Tab", "Enter", "Up", "B", "Shift+Right", "Ctrl+Up", "T"] {
        key(&mut a, k)?;
        assert!(a.drawing(), "{k}");
    }
    assert!(drawing(&a) != first);
    // With the pointer too, right over the place of the lane.
    let (from, to) = (spot(&a, 0), place(&a, 0., 0.6));
    drag(&mut a, from, to)?;
    for k in ["R", "I", "P", "C", "Down", "P"] {
        key(&mut a, k)?;
    }
    assert!(automation(&a) == line, "the lane was changed through the window");
    assert!(a.now.session.tracks[0].lane.clips == clips);
    // And back: the lane has the keys that it had, and the drawing rests.
    let drawn = kept(&a);
    key(&mut a, "Esc")?;
    see(&mut a);
    assert!(!a.drawing());
    assert_eq!(a.layers()[0], At::Strands);
    keys(&mut a, "Ctrl+A Down")?;
    assert!(automation(&a) != line);
    assert_eq!(kept(&a), drawn);
    // A list of lanes that waits for a word does not keep the keys below it.
    a.perform(commands::index("lanes.choose"))?;
    assert!(a.typing());
    a.perform(commands::index("shape.edit"))?;
    assert!(a.drawing() && !a.typing() && a.arrange.strands.finder.is_none());
    see(&mut a);
    key(&mut a, "Esc")?;
    assert!(!a.drawing());
    Ok(())
}

/// The key reference and the help are about the window while it is open, and
/// about the lane before and after.
#[test]
fn help_and_the_key_reference_know_which_curve_has_the_keys() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let list = &commands::registry().list;
    let mut a = arranged(dir.path())?;
    to_lane(&mut a)?;
    a.hover = None;
    assert_eq!(a.help_place().topic, "page.lanes");
    a.perform(commands::index("shape.edit"))?;
    see(&mut a);
    a.hover = None;
    assert_eq!(a.help_place().topic, "panel.curves");
    let below = a.layers_below();
    assert_eq!(below[0], At::Board);
    keys(&mut a, "Alt+Shift+Q")?;
    keys(&mut a, "Ctrl+F")?;
    see(&mut a);
    let book = help::use_tests::rows(&a);
    let mut own = 0;
    for (i, c) in list.iter().enumerate() {
        let works = |k: &keymap::Chord| a.desk.map.find(&below, *k) == Some(i);
        let here = a.desk.map.keys(i).iter().any(works);
        assert_eq!(book.contains(&i), here, "{}", c.id);
        if c.context == At::Board {
            assert!(c.id.starts_with("board.") && here, "{}", c.id);
            own += 1;
        }
    }
    assert!(own > 25, "{own}");
    // Every one of them has a text, and the topic of the window lists it.
    let mut a = arranged(dir.path())?;
    a.perform(commands::index("shape.edit"))?;
    see(&mut a);
    a.hover = None;
    key(&mut a, "Shift+F1")?;
    let panel = a.desk.help.panel.as_ref().context("no help")?;
    assert_eq!(panel.reader.place.topic, "panel.curves");
    Ok(())
}

/// The first edit of an older project gives its clips their notes. One that is
/// made in the window does the same as any other, and an undo takes both back.
#[test]
fn drawing_is_an_edit_like_any_other_for_an_older_project() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = arranged(dir.path())?;
    // As it was before clips had notes of their own.
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = a.now.session.tracks[0].sequence()?.notes;
    let old = session::sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])?;
    let modulation = a.now.session.tracks[0].lane.modulation.clone();
    a.now.session.tracks = vec![old];
    a.now.session.tracks[0].lane.modulation = modulation;
    a.undo.clear();
    let was = a.now.session.clone();
    assert!(!was.tracks[0].lane.phrased());
    // To look is no edit.
    a.perform(commands::index("shape.edit"))?;
    see(&mut a);
    key(&mut a, "Tab")?;
    assert!(a.now.session.tracks[0].lane == was.tracks[0].lane && steps(&a) == 0);
    keys(&mut a, "Home Up")?;
    let mut want = was.phrased()?;
    let goal = a.desk.board.as_ref().context("closed")?.goal;
    curve_set(&mut want, goal, &drawing(&a))?;
    assert!(want.tracks[0].lane.phrased());
    assert!(a.now.session.tracks[0].lane == want.tracks[0].lane);
    assert_eq!(steps(&a), 1);
    a.action(Undo)?;
    assert!(a.now.session.tracks[0].lane == was.tracks[0].lane);
    Ok(())
}

/// Automation curves, drawn curves, clips and presets of plug-ins lie beside
/// each other in the library. Each has its picture or its sound, and goes
/// where it belongs.
#[test]
fn both_kinds_of_curves_lie_beside_clips_and_plug_ins() -> Result<()> {
    let _plugins = crate::audio::plugins::tests::setup();
    let dir = tempfile::tempdir()?;
    let mut a = arranged(dir.path())?;
    let name = |a: &mut Studio, name: &str| -> Result<()> {
        a.type_text(name)?;
        key(a, "Enter")?;
        settle(a)
    };
    // Each under a name with the same word.
    a.perform(commands::index("shape.edit"))?;
    keys(&mut a, "Home Up Tab Down")?;
    let shape = drawing(&a);
    key(&mut a, "S")?;
    name(&mut a, "Zebra drawn")?;
    key(&mut a, "Esc")?;
    a.pick_clips(vec![(0, 0)]);
    a.perform(commands::index("preset.save-clip"))?;
    name(&mut a, "Zebra clip")?;
    a.perform(commands::index("go.automation"))?;
    see(&mut a);
    a.perform(commands::index("preset.save-curve"))?;
    name(&mut a, "Zebra automation")?;
    // A plug-in of the tests, as its page keeps it.
    let plugin = crate::audio::plugins::studio_tests::studio("big");
    a.arrange_change("Plug-in", |s| {
        session::hosted::insert(s, FIRST, plugin, None)?;
        s.settle_plugins();
        Ok(())
    })?;
    a.open_plugins()?;
    let uid = a.now.session.seats()[0].2.uid();
    let running = a.hosted_instance(uid)?;
    assert!(running.ready(Instant::now() + std::time::Duration::from_secs(20)));
    drop(running);
    key(&mut a, "Ctrl+Shift+K")?;
    name(&mut a, "Zebra plug-in")?;
    let library = dir.path().join("data/trackcraft/library");
    // Both sorts of curves have a folder, a name and a picture of their own.
    // The first is the one that automation curves always had.
    for (kind, folder, called, name) in [
        (Kind::Curve, "Curve", "Automation curve", "Zebra automation"),
        (Kind::Shape, "Drawn curve", "Drawn curve", "Zebra drawn"),
    ] {
        let path = browser::keep::path_for(&library, kind, name);
        assert_eq!(path.parent().and_then(Path::file_name), Some(folder.as_ref()));
        assert_eq!(kind.name(), called);
        let head = session::preset::peek(&path)?;
        assert_eq!(head.kind, kind);
        // Only the drawn ones are chosen by a picture.
        assert_eq!(head.facts.picture.is_empty(), kind == Kind::Curve, "{name}");
        assert!(Preset::read(&path).is_ok());
    }
    a.browser_panel()?;
    settle(&mut a)?;
    browser::tests::search(&mut a, "Zebra")?;
    see(&mut a);
    let count = a.browser.found.as_ref().map_or(0, |f| f.rows.len());
    assert_eq!(count, 4, "{}", a.status);
    // What has a sound is heard. The curves say that they have none.
    for (word, sounds) in [("clip", true), ("drawn", false), ("automation", false)] {
        browser::tests::search(&mut a, &format!("Zebra {word}"))?;
        a.status.clear();
        let before = a.now.id;
        let _ = key(&mut a, "Ctrl+Space");
        settle(&mut a)?;
        let made = a.browser.hear.made.take();
        assert_eq!(made.is_some_and(|m| m.is_ok()), sounds, "{word}: {}", a.status);
        assert_eq!(a.now.id, before, "{word}");
        see(&mut a);
    }
    // The drawn curve goes to the modulator, and leaves the lane alone.
    let line = automation(&a);
    key(&mut a, "Esc")?;
    with_mover(&mut a, Mover::Drawn)?;
    // The panel stayed open, and gets the keys again.
    a.browser_panel()?;
    assert!(a.browsing());
    settle(&mut a)?;
    browser::tests::search(&mut a, "Zebra drawn")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    a.perform(commands::index("shape.edit"))?;
    assert!(drawing(&a) == shape, "{}", a.status);
    assert!(automation(&a) == line);
    a.hosted_rest();
    Ok(())
}
