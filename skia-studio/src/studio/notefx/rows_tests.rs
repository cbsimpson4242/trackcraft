// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of a generator with keys, pointer and commands, without a window.
use super::*;
use crate::{
    paint,
    studio::{
        commands::{index, Context as Layer},
        keymap::Chord,
    },
    workspace,
};

/// A song with a generator on its first track, and its page.
fn open() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.midi_effects_for_test([Kind::Rows])?;
    a.perform(index("rows.open"))?;
    see(&mut a, 1440., 900., 1.)?;
    Ok(a)
}
fn see(a: &mut Studio, w: f32, h: f32, scale: f32) -> Result<()> {
    a.tick()?;
    a.refresh_tools(h);
    let size = ((w * scale) as i32, (h * scale) as i32);
    let mut surface = skia_safe::surfaces::raster_n32_premul(size).context("no surface")?;
    let mut hits = vec![];
    let canvas = surface.canvas();
    canvas.scale((scale, scale));
    let mut d = paint::Draw {
        canvas,
        fonts: &paint::Fonts::new()?,
        hits: &mut hits,
        sx: scale,
        sy: scale,
    };
    workspace::draw(&mut d, &a.view(), w, h);
    a.hits = hits;
    Ok(())
}
fn device(a: &Studio) -> Device {
    a.rows_device().unwrap()
}
fn keys(a: &mut Studio, all: &[&str]) -> Result<()> {
    for k in all {
        a.key(Chord::parse(k).with_context(|| k.to_string())?, false)?;
    }
    Ok(())
}
fn place(a: &Studio, part: Part) -> (f32, f32) {
    let hit = a.hits.iter().rfind(|h| h.action == Action::Rows(part));
    let h = hit.unwrap_or_else(|| panic!("{part:?} is not there"));
    (h.x + h.w / 2., h.y + h.h / 2.)
}
fn undone(a: &mut Studio, before: &Session) -> Result<()> {
    a.action(Action::Undo)?;
    let fx = |s: &Session| s.tracks[0].sequence().map(|q| q.fx);
    ensure!(fx(&a.now.session)? == fx(before)?, "more than one step");
    a.action(Action::Redo)
}

#[test]
fn steps_are_reached_and_changed_with_keys_alone() -> Result<()> {
    let mut a = open()?;
    assert!(a.rows_ready());
    assert_eq!(a.layers()[0], Layer::Rows);
    // To step 3 of row 2 and back over the edge.
    keys(&mut a, &["Right", "Right", "Down"])?;
    let r = &a.midi.fx.rows;
    assert_eq!((r.row, r.step), (1, 2));
    keys(&mut a, &["Space"])?;
    assert!(device(&a).cell(1, 2).on);
    let before = a.now.session.clone();
    keys(&mut a, &["Alt+Down"])?;
    assert_eq!(device(&a).cell(1, 2).velocity, 100 - CELL[1].step as u8);
    undone(&mut a, &before)?;
    keys(&mut a, &["Alt+Left"])?;
    assert_eq!(device(&a).cell(1, 2).velocity, 99 - CELL[1].step as u8);
    // The next values: chance and repeats.
    keys(&mut a, &["Page Down", "Page Down", "Alt+Up", "Alt+Up"])?;
    assert_eq!(device(&a).cell(1, 2).repeats, 3);
    keys(&mut a, &["T"])?;
    assert!(device(&a).cell(1, 2).tie);
    keys(&mut a, &["."])?;
    assert_eq!(device(&a).cell(1, 3).repeats, 3);
    assert!(!device(&a).cell(1, 2).on);
    keys(&mut a, &[","])?;
    assert_eq!(device(&a).cell(1, 2).repeats, 3);
    keys(&mut a, &["M"])?;
    assert_eq!(device(&a).get(at(1, own::MUTE)), 1);
    keys(&mut a, &["End"])?;
    assert_eq!(a.midi.fx.rows.step, 15);
    keys(&mut a, &["Right"])?;
    assert_eq!(a.midi.fx.rows.step, 0);
    keys(&mut a, &["Left", "Home", "Up", "Up"])?;
    assert_eq!((a.midi.fx.rows.row, a.midi.fx.rows.step), (7, 0));
    keys(&mut a, &["R"])?;
    assert!((0..16).any(|i| device(&a).cell(7, i).on));
    keys(&mut a, &["Delete"])?;
    assert!((0..16).all(|i| device(&a).cell(7, i) == Cell::default()));
    // Esc and Tab go between the steps and the controls.
    keys(&mut a, &["Esc"])?;
    assert!(!a.rows_ready());
    assert_ne!(a.layers()[0], Layer::Rows);
    a.panel.focus = Some(a.panel.tools.len() - 1);
    keys(&mut a, &["Tab"])?;
    assert!(a.rows_ready());
    keys(&mut a, &["Tab"])?;
    assert!(!a.rows_ready());
    assert_eq!(a.panel.focus, Some(0));
    keys(&mut a, &["Shift+Tab"])?;
    assert!(a.rows_ready());
    Ok(())
}

#[test]
fn a_drag_changes_a_step_in_one_undo_step() -> Result<()> {
    let mut a = open()?;
    let (x, y) = place(&a, Part::Cell(0, 4));
    let before = a.now.session.clone();
    // Half of the way of a drag is half of the range.
    a.press(x, y)?;
    a.motion(x, y + 20.);
    a.motion(x, y + THROW / 4.);
    // It is on the page, and not yet in the song.
    let shown = a.rows_shown().unwrap().cell(0, 4).velocity;
    assert_eq!(shown, 100 - 50);
    assert_eq!(a.note_device().unwrap().device.cell(0, 4).velocity, shown);
    assert_eq!(device(&a).cell(0, 4).velocity, 100);
    a.release()?;
    assert_eq!(device(&a).cell(0, 4).velocity, shown);
    undone(&mut a, &before)?;
    // A click turns it off, a stroke does the same to all under it.
    see(&mut a, 1440., 900., 1.)?;
    a.press(x, y)?;
    a.release()?;
    assert!(!device(&a).cell(0, 4).on);
    let (to, _) = place(&a, Part::Cell(0, 9));
    let before = a.now.session.clone();
    a.press(x, y)?;
    a.motion(to, y);
    a.release()?;
    assert!((4..=9).all(|i| device(&a).cell(0, i).on));
    undone(&mut a, &before)?;
    // Back to where it began is no change at all.
    let id = a.now.id;
    let (x, y) = place(&a, Part::Cell(0, 6));
    a.press(x, y)?;
    a.motion(x, y - 30.);
    a.motion(x, y);
    a.release()?;
    assert_eq!(a.now.id, id);
    // The right button clears a step, and the lamp mutes the row.
    a.secondary(x, y)?;
    assert_eq!(device(&a).cell(0, 6), Cell::default());
    let (x, y) = place(&a, Part::Mute(3));
    a.press(x, y)?;
    a.release()?;
    assert_eq!(device(&a).get(at(3, own::MUTE)), 1);
    assert_eq!(a.midi.fx.rows.row, 3);
    Ok(())
}

#[test]
fn shift_makes_a_drag_finer() -> Result<()> {
    let mut a = open()?;
    let mut ways = vec![];
    for fine in [false, true] {
        see(&mut a, 1440., 900., 1.)?;
        let (x, y) = place(&a, Part::Cell(0, 4));
        a.modifiers(fine, false, false);
        a.press(x, y)?;
        a.motion(x, y + THROW / 4.);
        a.release()?;
        a.modifiers(false, false, false);
        ways.push(100 - device(&a).cell(0, 4).velocity);
        a.action(Action::Undo)?;
    }
    assert!(ways[0] == 50 && (1..=ways[0] / 4).contains(&ways[1]), "{ways:?}");
    Ok(())
}

#[test]
fn rows_have_their_own_length_and_every_control_works() -> Result<()> {
    let mut a = open()?;
    a.midi.fx.rows.row = 2;
    a.refresh_tools(900.);
    for (i, k) in [
        (6, own::CHANNEL),
        (7, own::PLAYS),
        (9, own::STEPS),
        (10, own::RATE),
        (11, own::WAY),
        (12, own::SWING),
        (13, own::SEED),
    ] {
        let before = device(&a).get(at(2, k));
        a.adjust(i, 1)?;
        a.refresh_tools(900.);
        let spec = Kind::Rows.specs()[at(2, k)];
        assert_eq!(device(&a).get(at(2, k)), spec.turn(before, 1), "{k}");
        // The control has a curve of its own.
        let (_, p) = a.parameter(Tool(i)).context("no parameter")?;
        let info = auto::info(&a.now.session, Owner::Track(0), &p).unwrap();
        assert!(info.name.contains("Row 3"), "{}", info.name);
    }
    assert_eq!(a.panel.tools[8].label, "Moved by");
    // The chosen step stays inside of a row that gets shorter.
    a.midi.fx.rows.step = 16;
    a.adjust(9, -1)?;
    assert_eq!(device(&a).row_steps(2), 16);
    assert_eq!(a.midi.fx.rows.step, 15);
    // And a step has one too, for the value on the page.
    a.midi.fx.rows.field = 2;
    let step = Action::Rows(Part::Cell(2, 4));
    let (_, p) = a.parameter(step).context("no parameter")?;
    let info = auto::info(&a.now.session, Owner::Track(0), &p).unwrap();
    assert!(info.name.ends_with("Row 3 step 5 chance"), "{}", info.name);
    Ok(())
}

#[test]
fn what_is_heard_becomes_a_clip_in_one_step() -> Result<()> {
    let mut a = open()?;
    a.cursor = 0;
    let to = tempo::bar(&a.now.session.sections(), 2);
    let want = a.now.session.made_notes(0, 0, (0, to))?;
    assert!(!want.is_empty());
    let before = a.now.session.clone();
    a.perform(index("rows.write"))?;
    let t = &a.now.session.tracks[0];
    assert!(!t.sequence()?.fx.0[0].on, "it would play twice");
    let clip = &t.lane.clips[a.now.clip];
    assert_eq!(clip.start, 0);
    undone(&mut a, &before)?;
    let t = &a.now.session.tracks[0];
    let fx = t.sequence()?.fx;
    assert!(!fx.0[0].on);
    Ok(())
}

#[test]
fn nothing_changes_while_a_performance_runs() -> Result<()> {
    let mut a = open()?;
    let id = a.now.id;
    a.live.running = true;
    let (x, y) = place(&a, Part::Cell(0, 0));
    assert!(a.press(x, y).is_err());
    a.release()?;
    assert!(a.secondary(x, y).is_err());
    let _ = keys(&mut a, &["Space"]);
    let _ = keys(&mut a, &["R"]);
    assert!(a.perform(index("rows.write")).is_err());
    assert_eq!(a.now.id, id);
    // Looking around is still possible.
    keys(&mut a, &["Right"])?;
    assert_eq!(a.midi.fx.rows.step, 1);
    Ok(())
}

#[test]
fn the_page_draws_at_every_size_with_rows_of_other_lengths() -> Result<()> {
    let mut a = open()?;
    let mut d = device(&a);
    fill(&mut d);
    for (r, n) in [16, 5, 7, 12, 64, 1, 33, 3].into_iter().enumerate() {
        d.values[at(r, own::STEPS)] = n;
        d.shake_row(r, r as u64);
    }
    a.fx_apply("", Chain(vec![d]))?;
    for (w, h, scale) in [
        (1440., 900., 1.),
        (1160., 740., 1.),
        (1160., 740., 1.25),
        (1160., 740., 2.),
    ] {
        for field in 0..NAMES.len() {
            a.midi.fx.rows.field = field;
            see(&mut a, w, h, scale)?;
            let steps = a.hits.iter().filter(|h| match h.action {
                Action::Rows(Part::Cell(..)) => {
                    assert!(h.x > 0. && h.x + h.w <= w);
                    assert!(h.w >= 3. && h.h >= 8., "{} {}", h.w, h.h);
                    true
                }
                _ => false,
            });
            assert_eq!(steps.count(), 16 + 5 + 7 + 12 + 64 + 1 + 33 + 3);
            let tools = a.hits.iter().filter(|h| matches!(h.action, Tool(_)));
            for t in tools {
                let fits = t.x >= 0. && t.y + t.h <= h && t.w > 90. && t.h >= 20.;
                assert!(fits, "{w} {h}: {} {} {} {}", t.x, t.y, t.w, t.h);
            }
        }
    }
    // And quickly.
    let began = Instant::now();
    for _ in 0..20 {
        see(&mut a, 1440., 900., 1.)?;
    }
    let each = began.elapsed() / 20;
    println!("a frame with {} steps: {each:?}", 141);
    Ok(())
}

#[test]
fn heads_follow_the_song() -> Result<()> {
    let mut a = open()?;
    let mut d = device(&a);
    fill(&mut d);
    d.values[at(1, own::STEPS)] = 5;
    d.values[all::PLAYS] = 1;
    a.fx_apply("", Chain(vec![d]))?;
    let track = a.now.track;
    let map = a.now.session.sections();
    // Half way through the seventh sixteenth.
    let frame = tempo::frame(&map, 6.5 / 4.);
    let mut p = a.now.session.probe(track, 0, frame).context("no clip")?;
    let heads = p.heads(frame).context("no heads")?;
    assert_eq!((heads[0], heads[1]), (Some(6), Some(1)));
    Ok(())
}

/// The same page with the strokes of a strum.
fn strum() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.midi_effects_for_test([Kind::Strum])?;
    a.perform(index("rows.open"))?;
    see(&mut a, 1440., 900., 1.)?;
    Ok(a)
}

#[test]
fn strokes_are_changed_with_keys_and_turn_their_pattern_on() -> Result<()> {
    let mut a = strum()?;
    assert_eq!(a.layers()[0], Layer::Rows);
    assert_eq!(device(&a).get(strum::PATTERN), 0);
    let before = a.now.session.clone();
    keys(&mut a, &["Right", "Space"])?;
    let d = device(&a);
    assert_eq!((d.stroke(1).way, d.get(strum::PATTERN)), (Way::Up, 1));
    undone(&mut a, &before)?;
    // Muted, a rest, and down again.
    for way in [Way::Muted, Way::Rest, Way::Down] {
        keys(&mut a, &["Space"])?;
        assert_eq!(device(&a).stroke(1).way, way);
    }
    // Velocity, then speed, then strings.
    keys(
        &mut a,
        &["Alt+Down", "Page Down", "Alt+Right", "Page Down", "Alt+Up"],
    )?;
    let s = device(&a).stroke(1);
    let less = 100 - STROKE[1].step as u8;
    assert_eq!((s.velocity, s.speed, s.get(3)), (less, 101, 1));
    keys(&mut a, &["."])?;
    assert_eq!(device(&a).stroke(2), s);
    // A strum has one row, no ties and nothing to mute.
    keys(&mut a, &["Down"])?;
    assert_eq!(a.midi.fx.rows.row, 0);
    let id = a.now.id;
    for k in ["T", "M"] {
        let _ = keys(&mut a, &[k]);
    }
    assert_eq!(a.now.id, id);
    keys(&mut a, &["Delete"])?;
    assert!((0..8).all(|i| device(&a).stroke(i).way == Way::Rest));
    keys(&mut a, &["R"])?;
    assert_ne!(device(&a).stroke(0).way, Way::Rest);
    Ok(())
}

#[test]
fn patterns_and_controls_of_a_strum_work() -> Result<()> {
    let mut a = strum()?;
    for (i, p) in PATTERNS.iter().enumerate() {
        a.adjust(1, 1)?;
        a.refresh_tools(900.);
        let d = device(&a);
        assert_eq!((d.strum_pattern(), d.get(strum::PATTERN)), (Some(i), 1));
        assert_eq!(a.panel.tools[1].value, p.0);
    }
    for (i, k) in [
        (3, strum::PATTERN),
        (6, strum::COUNT),
        (7, strum::RATE),
        (8, strum::SWING),
        (9, strum::START),
        (10, strum::TIME),
        (11, strum::ORDER),
    ] {
        let was = device(&a).get(k);
        a.adjust(i, 1)?;
        assert_eq!(
            device(&a).get(k),
            Kind::Strum.specs()[k].turn(was, 1),
            "{k}"
        );
        let (_, p) = a.parameter(Tool(i)).context("no parameter")?;
        let info = auto::info(&a.now.session, Owner::Track(0), &p);
        assert!(info.is_some(), "{k}");
    }
    let step = Action::Rows(Part::Cell(0, 4));
    let (_, p) = a.parameter(step).context("no parameter")?;
    let info = auto::info(&a.now.session, Owner::Track(0), &p).unwrap();
    assert!(info.name.ends_with("Stroke 5 velocity"), "{}", info.name);
    // What can be done with a row and as a clip is there as well.
    let names = |r: std::ops::Range<usize>| {
        let tools = a.panel.tools[r].iter();
        tools.map(|t| t.label.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(4..6), ["Randomize row", "Shift row"]);
    assert_eq!(names(12..14), ["Bars to write", "Write to a clip"]);
    a.adjust(3, 1)?;
    a.cursor = 0;
    a.adjust(13, 1)?;
    assert!(!device(&a).on, "{}", a.status);
    Ok(())
}

#[test]
fn strokes_draw_at_every_size_and_take_a_drag() -> Result<()> {
    let mut a = strum()?;
    for (count, w, h, scale) in [
        (8, 1440., 900., 1.),
        (32, 1160., 740., 1.),
        (3, 1160., 740., 1.25),
        (32, 1160., 740., 2.),
    ] {
        let d = device(&a).strummed(2).with(strum::COUNT, count);
        a.fx_apply("", Chain(vec![d]))?;
        for field in 0..STROKES.len() {
            a.midi.fx.rows.field = field;
            see(&mut a, w, h, scale)?;
            let cells = a.hits.iter().filter(|h| match h.action {
                Action::Rows(Part::Cell(..)) => {
                    assert!(h.x > 0. && h.x + h.w <= w && h.w >= 10. && h.h >= 60.);
                    true
                }
                _ => false,
            });
            assert_eq!(cells.count(), count as usize);
        }
    }
    a.midi.fx.rows.field = 1;
    see(&mut a, 1440., 900., 1.)?;
    let (x, y) = place(&a, Part::Cell(0, 6));
    let (before, was) = (a.now.session.clone(), device(&a).stroke(6));
    a.press(x, y)?;
    a.motion(x, y - 24.);
    a.release()?;
    let s = device(&a).stroke(6);
    assert!(s.velocity > was.velocity && s.way == was.way);
    undone(&mut a, &before)?;
    // The picture on the other page has the pattern as well.
    a.open_notefx(Page::Devices)?;
    see(&mut a, 1160., 740., 1.)
}

#[test]
fn a_timing_shape_sets_three_settings_and_no_more_is_stored_than_is_used() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.midi_effects_for_test([Kind::Humanize])?;
    a.open_notefx(Page::Devices)?;
    see(&mut a, 1160., 740., 1.)?;
    let at = |a: &Studio| a.panel.tools.iter().position(|t| t.label == "Timing shape");
    let i = at(&a).context("no such control")?;
    let chain = |a: &Studio| a.fx_chain().unwrap().get(0).unwrap().clone();
    for (k, (name, to)) in SHAPES.iter().enumerate() {
        a.adjust(i, 1)?;
        see(&mut a, 1160., 740., 1.)?;
        let d = chain(&a);
        assert_eq!(d.shape(), Some(k));
        assert_eq!([d.get(0), d.get(1), d.get(4)], *to);
        assert_eq!(a.panel.tools[i].value, *name);
        // Laid back is never early, so nothing of it is in the file.
        assert_eq!(d.values.len(), if to[2] == 0 { 4 } else { 5 });
    }
    Ok(())
}
