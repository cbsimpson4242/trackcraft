// SPDX-License-Identifier: GPL-3.0-or-later
//! The curve window beside tools, automation clips and relative curves.
use super::*;
use crate::audio::{
    automation::{self as auto, Layer, Point, Shape},
    modulation::kinds::DRAWN_HEAD,
};
use tools::{Editor, Tool};

const FIRST: Owner = Owner::Track(0);

/// While the curve window is open no tool is chosen or used, by its key, from
/// the list of commands or from the network, and the program says why. What
/// was in hand is there again behind it.
#[test]
fn tools_do_not_apply_in_the_curve_window_and_say_so() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    with_mover(&mut a, Mover::Drawn)?;
    a.tool_pick(Editor::Arrange, Tool::Knife)?;
    a.perform(commands::index("shape.edit"))?;
    see(&mut a);
    assert!(a.drawing());
    let (before, id) = (kept(&a), a.now.id);
    let all = commands::registry().list.iter().enumerate();
    let tools: Vec<_> = all.filter(|(_, c)| c.id.starts_with("tool.")).collect();
    assert_eq!(tools.len(), 9);
    for (i, c) in &tools {
        assert!(a.blocked_in(*i, &a.layers()).is_some_and(|w| w.contains("curve window")), "{}", c.id);
        a.status.clear();
        let _ = a.perform(*i);
        assert!(a.drawing() && a.tool_of(Editor::Arrange) == Some(Tool::Knife), "{}", c.id);
        for k in &c.defaults {
            key(&mut a, &k.to_string())?;
        }
    }
    assert_eq!(a.tool_of(Editor::Arrange), Some(Tool::Knife));
    // Nothing is selected behind it either.
    let clips = a.arrange.clips.clone();
    for c in ["select.track", "select.to-end", "select.invert"] {
        assert!(a.blocked_in(commands::index(c), &a.layers()).is_some(), "{c}");
    }
    assert!(kept(&a) == before && a.now.id == id && a.arrange.clips == clips);
    // The pointer draws as it always does there, whatever is in hand.
    let (from, to) = (spot(&a, 0), place(&a, 0., 0.6));
    drag(&mut a, from, to)?;
    assert!(kept(&a) != before);
    key(&mut a, "Esc")?;
    see(&mut a);
    assert!(!a.drawing() && tools.iter().take(5).all(|(i, _)| a.blocked_in(*i, &a.layers()).is_none()));
    key(&mut a, "6")?;
    assert_eq!(a.tool_of(a.tool_editor()), Some(Tool::Pencil));
    Ok(())
}

/// The level of a point of the drawn curve has an automation clip and a curve
/// that adds to it. The window changes the drawing all the same: its other
/// points, and the level that this one has where nothing is automated.
#[test]
fn a_curve_is_drawn_while_an_automation_clip_plays_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    with_mover(&mut a, Mover::Drawn)?;
    let list = &a.now.session.tracks[0].lane.modulation.list;
    let m = list.last().context("no modulator")?;
    let level = m.address(DRAWN_HEAD + 1);
    let more = level.kind(Some(Layer::Add));
    a.arrange_change("Clip", |s| {
        let line = vec![Point::new(0, 0.1, Shape::Linear), Point::new(40_000, 0.9, Shape::Linear)];
        auto::store(s, FIRST, &level, line)?;
        s.make_block(FIRST, &level, (0, 48_000))?;
        auto::store(s, FIRST, &more, vec![Point::new(0, 0.6, Shape::Linear)])
    })?;
    let state = |a: &Studio| {
        let s = &a.now.session;
        (
            s.blocks(FIRST, &level).to_vec(),
            auto::points(s, FIRST, &level),
            auto::points(s, FIRST, &more),
        )
    };
    let before = state(&a);
    assert_eq!(before.0.len(), 1);
    a.perform(commands::index("shape.edit"))?;
    see(&mut a);
    assert!(a.drawing(), "{}", a.status);
    let was = drawing(&a);
    for k in ["Home", "Up", "Right", "Up", "T", "Ctrl+Up"] {
        key(&mut a, k)?;
    }
    let (from, to) = (spot(&a, 0), place(&a, 0., 0.7));
    drag(&mut a, from, to)?;
    assert!(drawing(&a) != was);
    assert!(state(&a) == before, "automation was changed through the window");
    sound(&a, dir.path())?;
    a.now.session.check_whole()?;
    // Playback has both.
    let out = audio::tests::render(&a.now.session)?;
    assert!(out.iter().all(|x| x.is_finite()));
    a.perform(commands::index("edit.undo"))?;
    assert!(state(&a) == before);
    Ok(())
}
