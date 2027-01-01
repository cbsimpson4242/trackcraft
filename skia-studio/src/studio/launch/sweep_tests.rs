// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in the grid, by pointer and by keys: on tracks, on the
//! scenes of folders and on buses, and their curves on the automation page.
use super::super::{
    control::{net::host::allowed, profile::Pad, read_at},
    shell_tests::{click, find, look, middle, SIZES},
};
use super::*;
use crate::audio::automation::{Layer, Owner, Param, Point, Shape};
use envelope::Key as Curves;
use session::{
    launcher::{Ending, Rail, Sweep},
    tempo::QUARTER,
};

const BEAT: u64 = 24_000;

fn run(a: &mut Studio, id: &str) -> Result<()> {
    a.perform(commands::index(id))
}
fn why(a: &Studio, id: &str) -> Option<&'static str> {
    a.blocked_in(commands::index(id), &[commands::Context::Launcher])
}
fn ramp(quarters: u64, param: Param, from: f32, to: f32) -> Sweep {
    let mut x = Sweep::new(quarters);
    let point = |at, value| Point::new(at, value, Shape::Linear);
    x.curves = vec![audio::automation::Curve {
        param,
        label: String::new(),
        points: vec![point(0, from), point(quarters * QUARTER, to)],
    }];
    x
}
/// The project of the other tests with a folder around its first track and a
/// bus beside it, launched on quarters.
fn grid() -> Result<(Studio, u16, u16)> {
    let mut a = studio()?;
    let s = &mut a.now.session;
    s.set_launch_quantum(Quantum::Quarter);
    let echo = s.routing.add("Echo")?;
    let (folder, _) = s.fold_tracks(&[0, 1], "Pair")?;
    s.use_phrases_everywhere()?;
    a.arrange_refresh();
    a.grid_tidy();
    Ok((a, folder, echo))
}
fn covered(r: &Rig, rail: Rail, p: &Param) -> Option<f32> {
    r.app.live.covered(rail.owner(), p)
}
#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.02, "{a} is not {b}");
}

#[test]
fn a_new_one_is_made_drawn_and_launched_by_keys() -> Result<()> {
    let mut a = studio()?;
    a.now.session.set_launch_quantum(Quantum::Quarter);
    a.now.session.use_phrases_everywhere()?;
    let before = a.now.session.clone();
    // A slot with music has no room for one.
    assert_eq!(why(&a, "launcher.automation"), Some(launch::sweeps::TAKEN));
    assert!(run(&mut a, "launcher.automation").is_err());
    a.grid_key(Key::Move(1, 0), false)?;
    assert_eq!(why(&a, "launcher.automation"), None);
    run(&mut a, "launcher.automation")?;
    let row = Rail::Track(0);
    assert_eq!(a.now.session.sweep(row, 1).unwrap().len, 16 * QUARTER);
    assert_eq!((a.tab, a.undo.len()), (Tab::Tools(10), 1));
    assert_eq!(a.curve_owner(), Owner::Slot(row, 1));
    // It has no curve yet, so the list of settings is open.
    assert!(a.choosing());
    a.curve_refresh();
    let items = &a.curve_page().chooser.as_ref().unwrap().items;
    assert!(items.len() > 5 && items.iter().all(|i| !i.name.contains("Tempo")));
    a.choose_text("Volume")?;
    a.curve_key(Curves::Adjust(1), false)?;
    a.cursor = 0;
    a.curve_key(Curves::Insert, false)?;
    let points = |a: &Studio| {
        let x = a.now.session.sweep(row, 1).unwrap();
        assert_eq!(x.curves[0].param, Param::Volume);
        x.curves[0].points.clone()
    };
    assert_eq!(points(&a).len(), 1);
    a.curve_key(Curves::Shift(1), false)?;
    assert_eq!(points(&a)[0].at, QUARTER / 4);
    // Nothing of it goes into the lane of the track.
    assert_eq!(audio::automation::curves(&a.now.session, row.owner()).iter().count(), 0);
    // The whole clip is on show, so there is nothing to scroll.
    a.curve_refresh();
    let w = a.curve_page().whole.expect("a clip of the launcher");
    assert_eq!((w.len, w.round), (16 * BEAT, Some((0, 16 * BEAT))));
    assert!(a.curve_key(Curves::Scroll(1), false).is_err());
    // Back in the grid the slot says what lies in it, and opens again.
    a.action(Action::Tab(Tab::Tools(9)))?;
    assert_eq!(a.live.slot, 1);
    a.grid_key(Key::Move(0, 0), false)?;
    run(&mut a, "launcher.edit")?;
    assert_eq!(a.curve_owner(), Owner::Slot(row, 1));
    a.action(Action::Tab(Tab::Tools(9)))?;
    while !a.undo.is_empty() {
        a.action(Undo)?;
    }
    assert_eq!(a.now.session.tracks[0].lane, before.tracks[0].lane);
    Ok(())
}

#[test]
fn the_page_of_a_clip_is_edited_by_the_pointer_on_its_own_grid() -> Result<()> {
    let mut a = studio()?;
    a.now.session.use_phrases_everywhere()?;
    let row = Rail::Track(0);
    a.grid_change("One", |s| {
        s.put_sweep(row, 1, Some(ramp(8, Param::Volume, 0.2, 0.8)))
    })?;
    a.curve_of_slot(row, 1)?;
    a.snap = true;
    look(&mut a, SIZES[0]);
    let h = find(&a, Curve);
    let (x, y) = (h.x + h.w * 0.2505, h.y + h.h / 2.);
    a.press(x, y)?;
    a.release()?;
    let c = &a.now.session.sweep(row, 1).unwrap().curves[0];
    assert_eq!(c.points.len(), 3);
    // A quarter of eight beats, on the grid.
    assert_eq!(c.points[1].at, 2 * QUARTER);
    // Where the song scrolls to makes no difference.
    let was = a.curve_page().whole;
    a.start = 48_000;
    a.curve_refresh();
    assert_eq!(a.curve_page().whole.map(|w| w.len), was.map(|w| w.len));
    // The kinds of curves are those of a track, and there is no lane to merge.
    a.action(Auto(envelope::Part::Do(envelope::Control::Kind)))?;
    let c = &a.now.session.sweep(row, 1).unwrap().curves[0];
    assert_eq!(c.param, Param::Volume.kind(Some(Layer::Add)));
    assert!(a.action(Auto(envelope::Part::Do(envelope::Control::Flatten))).is_err());
    a.action(Auto(envelope::Part::Do(envelope::Control::Remove)))?;
    assert!(a.now.session.sweep(row, 1).unwrap().curves.is_empty());
    // The owner goes round through the slot and back to it.
    let mut seen = vec![];
    for _ in 0..8 {
        a.curve_key(Curves::Owner(1), false)?;
        seen.push(a.curve_owner());
        if seen.last() == Some(&Owner::Slot(row, 1)) {
            break;
        }
    }
    assert_eq!(seen.last(), Some(&Owner::Slot(row, 1)));
    assert!(seen.contains(&Owner::Track(0)));
    Ok(())
}

#[test]
fn rows_of_tracks_folders_and_buses_launch_theirs() -> Result<()> {
    let (mut a, folder, echo) = grid()?;
    let pair = Rail::Bus(a.group_bus(folder).context("no bus")?);
    let bus = Rail::Bus(echo);
    a.grid_change("All", |s| {
        s.put_sweep(Rail::Track(1), 0, Some(ramp(4, Param::Volume, 0., 1.)))?;
        s.put_sweep(pair, 0, Some(ramp(4, Param::Volume, 0.5, 0.7)))?;
        s.put_sweep(bus, 0, Some(ramp(4, Param::Volume, 0.1, 0.3)))
    })?;
    assert_eq!(
        a.grid_rows().last(),
        Some(&launch::groups::Row::Bus(echo)),
        "buses are below everything"
    );
    let mut r = Rig::new(a)?;
    let on = |r: &Rig| {
        [pair, Rail::Track(1), bus].map(|x| r.app.live.state(x.number(), 0) == Now::Playing)
    };
    // The scene of the folder is its clips and its own automation.
    r.app.group_focus(folder, 0);
    r.key(Key::Enter(false))?;
    r.run(BEAT + 13_000)?;
    assert_eq!(on(&r), [true, true, false]);
    assert_eq!(r.state(0, 0), Now::Playing);
    near(covered(&r, pair, &Param::Volume).unwrap(), 0.525);
    near(covered(&r, Rail::Track(1), &Param::Volume).unwrap(), 0.13);
    assert_eq!(covered(&r, bus, &Param::Volume), None);
    r.key(Key::Stop(false))?;
    r.run(3 * BEAT)?;
    assert_eq!(on(&r), [false; 3]);
    // Its automation alone.
    r.app.group_focus(folder, 0);
    assert_eq!(why(&r.app, "launcher.alone"), None);
    run(&mut r.app, "launcher.alone")?;
    r.out.settle();
    r.run(5 * BEAT)?;
    assert_eq!(on(&r), [true, false, false]);
    assert_ne!(r.state(0, 0), Now::Playing);
    // A bus has nothing else.
    r.app.rail_focus(bus, 0);
    assert_eq!(r.app.live.bus, Some(echo));
    r.key(Key::Enter(false))?;
    r.run(7 * BEAT)?;
    assert_eq!(on(&r), [true, false, true]);
    // The whole scene, and all of it at once to an end.
    r.key(Key::Enter(true))?;
    r.run(9 * BEAT)?;
    assert_eq!(on(&r), [true; 3]);
    r.key(Key::Stop(true))?;
    r.run(11 * BEAT)?;
    assert_eq!(on(&r), [false; 3]);
    r.key(Key::Back(true))?;
    r.run(13 * BEAT)?;
    assert!(!r.app.live.owns_any());
    assert_eq!(covered(&r, bus, &Param::Volume), None);
    r.app.pause()
}

#[test]
fn slots_are_copied_moved_named_and_cleared_like_others() -> Result<()> {
    let (mut a, folder, echo) = grid()?;
    let pair = Rail::Bus(a.group_bus(folder).context("no bus")?);
    let bus = Rail::Bus(echo);
    let one = ramp(4, Param::Volume, 0., 1.);
    a.grid_change("One", |s| s.put_sweep(bus, 0, Some(one.clone())))?;
    a.rail_focus(bus, 0);
    let steps = |a: &Studio| a.undo.len();
    let n = steps(&a);
    // To another row, whose settings are called the same.
    a.grid_key(Key::Copy, false)?;
    a.rail_focus(pair, 2);
    a.grid_key(Key::Paste, false)?;
    let has = |a: &Studio, rail, j| a.now.session.sweep(rail, j).cloned();
    assert_eq!(has(&a, pair, 2), Some(one.clone()));
    a.grid_focus(1, 3);
    a.grid_key(Key::Paste, false)?;
    assert_eq!(has(&a, Rail::Track(1), 3), Some(one.clone()));
    assert_eq!(steps(&a), n + 2);
    // Along its row, and to the next one.
    a.rail_focus(bus, 0);
    a.grid_key(Key::Carry(1, 0), false)?;
    assert_eq!((has(&a, bus, 0), has(&a, bus, 1)), (None, Some(one.clone())));
    a.grid_key(Key::Duplicate, false)?;
    assert_eq!((a.live.bus, a.live.slot), (Some(echo), 2));
    assert_eq!(has(&a, bus, 2), Some(one.clone()));
    a.grid_key(Key::Delete, false)?;
    assert_eq!(has(&a, bus, 2), None);
    // Music and automation of one row change places.
    a.grid_focus(0, 0);
    a.grid_change("Two", |s| s.put_sweep(Rail::Track(0), 1, Some(one.clone())))?;
    a.live.slot = 1;
    a.grid_key(Key::Carry(-1, 0), false)?;
    assert_eq!(has(&a, Rail::Track(0), 0), Some(one.clone()));
    assert!(a.now.session.tracks[0].lane.slot(1).is_some());
    // What only clips with music do is refused with the reason.
    a.rail_focus(bus, 1);
    for k in [Key::Arm, Key::Pin] {
        assert!(a.grid_refusal(k).is_some(), "{k:?}");
        assert!(a.grid_key(k, false).is_err(), "{k:?}");
    }
    assert!(why(&a, "launcher.link").is_some());
    // A name and a color are its own.
    a.grid_key(Key::Color(1), false)?;
    let x = has(&a, bus, 1).unwrap();
    assert_ne!(x.cue().color, 0);
    // Left out, brought back, and written about.
    run(&mut a, "launcher.rest")?;
    assert!(has(&a, bus, 1).unwrap().off);
    run(&mut a, "launcher.rest")?;
    assert!(!has(&a, bus, 1).unwrap().off);
    run(&mut a, "launcher.comment")?;
    assert!(a.desk.comment.is_some());
    a.desk.comment = None;
    Ok(())
}

#[test]
fn its_settings_are_under_the_grid_and_in_the_inspector() -> Result<()> {
    let (mut a, _, echo) = grid()?;
    let bus = Rail::Bus(echo);
    a.grid_change("One", |s| {
        s.put_sweep(bus, 0, Some(ramp(4, Param::Volume, 0., 1.)))
    })?;
    a.rail_focus(bus, 0);
    let chip = |a: &Studio, k: Knob| {
        let all = a.grid_chips();
        all.into_iter().find(|c| c.knob == k).map(|c| c.value)
    };
    let x = |a: &Studio| a.now.session.sweep(bus, 0).unwrap().clone();
    assert_eq!(chip(&a, Knob::Ending).as_deref(), Some("Lane"));
    for want in [Ending::Keep, Ending::Back, Ending::Lane] {
        run(&mut a, "launcher.set.ending")?;
        assert_eq!(x(&a).end, want);
    }
    run(&mut a, "launcher.set.ending.lower")?;
    assert_eq!(x(&a).end, Ending::Back);
    // Steps of a sixteenth, whatever the tempo is.
    a.now.session.bpm = session::tempo::Bpm::near(133.3);
    run(&mut a, "launcher.set.length")?;
    assert!(x(&a).len > 4 * QUARTER && x(&a).len % (QUARTER / 4) == 0);
    run(&mut a, "launcher.set.length.lower")?;
    assert_eq!(x(&a).len, 4 * QUARTER);
    run(&mut a, "launcher.set.loop-from")?;
    assert!(x(&a).cue().loop_start > 0);
    run(&mut a, "launcher.set.loop")?;
    assert!(!x(&a).cue().looped);
    run(&mut a, "launcher.set.mode")?;
    run(&mut a, "launcher.set.then")?;
    assert!(x(&a).cue().next.is_some());
    // Automation has no takes.
    assert!(chip(&a, Knob::Which).is_none() && chip(&a, Knob::Comp).is_none());
    a.inspect_refresh();
    let rows = &a.inspector.rows;
    let of = |name: &str| rows.iter().find(|r| r.section == inspector::SLOT && r.label == name);
    assert_eq!(of("Active").unwrap().value, "On");
    assert!(of("Volume").is_some(), "its curves are listed");
    assert!(!rows.iter().any(|r| r.section == inspector::SCENE));
    Ok(())
}

#[test]
fn curves_are_edited_and_started_again_while_they_play() -> Result<()> {
    let mut a = studio()?;
    a.now.session.set_launch_quantum(Quantum::Quarter);
    a.now.session.use_phrases_everywhere()?;
    let row = Rail::Track(0);
    a.grid_change("One", |s| {
        s.put_sweep(row, 1, Some(ramp(8, Param::Volume, 0.2, 0.2)))
    })?;
    a.live.slot = 1;
    let mut r = Rig::new(a)?;
    r.key(Key::Enter(false))?;
    r.run(2 * BEAT)?;
    near(covered(&r, row, &Param::Volume).unwrap(), 0.2);
    r.app.curve_of_slot(row, 1)?;
    // The knob and the page show what the clip does.
    near(r.app.param_now(row.owner(), &Param::Volume).unwrap(), 0.2);
    r.app.curve_key(Curves::All, false)?;
    for _ in 0..30 {
        r.app.curve_key(Curves::Raise(1), true)?;
    }
    let points = r.app.now.session.sweep(row, 1).unwrap().curves[0].points.clone();
    points.iter().for_each(|p| near(p.value, 0.5));
    r.out.settle();
    r.run(3 * BEAT)?;
    assert!(r.app.play.is_some(), "it goes on playing");
    near(covered(&r, row, &Param::Volume).unwrap(), 0.5);
    // Again from the chosen point of its curve.
    r.app.envelope.selected.clear();
    assert!(r.app.again(true, false).is_err());
    r.app.curve_key(Curves::Insert, false)?;
    let at = r.app.envelope.selected[0];
    r.app.again(true, true)?;
    r.out.settle();
    let asked = r.played;
    r.run(asked + BEAT / 2)?;
    let e = r.app.live.heard[&row.number()].clone();
    assert!(e.frame >= asked && e.from == at, "{} {at}", e.from);
    // A hand comes first and writes into the lane, never into the slot.
    let slot = r.app.now.session.sweep(row, 1).cloned();
    r.app.pause()?;
    assert_eq!(r.app.now.session.sweep(row, 1).cloned(), slot);
    Ok(())
}

#[test]
fn pads_places_and_screen_readers_tell_of_them() -> Result<()> {
    let mut a = studio()?;
    a.now.session.set_launch_quantum(Quantum::Quarter);
    a.now.session.use_phrases_everywhere()?;
    let mut x = ramp(4, Param::Volume, 0., 1.);
    x.set_cue(|c| c.name = "Rise".into());
    a.grid_change("One", |s| s.put_sweep(Rail::Track(1), 0, Some(x)))?;
    let mut r = Rig::new(a)?;
    let read = |r: &mut Rig, path: &str| read_at(&mut r.app, path);
    assert_eq!(r.app.pad_state(1, 0), Pad::Loaded);
    assert_eq!(read(&mut r, "grid.cell.2.1.name"), "Rise");
    r.app.pad_press(1, 0, true);
    r.out.settle();
    r.run(512)?;
    assert_eq!(r.app.pad_state(1, 0), Pad::Queued);
    r.run(BEAT + 2 * BEAT + BEAT / 2)?;
    assert_eq!(r.app.pad_state(1, 0), Pad::Playing);
    let part: f64 = read(&mut r, "grid.cell.2.1.progress").parse()?;
    assert!((part - 0.625).abs() < 0.05, "{part}");
    assert_eq!(read(&mut r, "grid.cell.2.1.round"), "1");
    // An empty pad stops the automation of its track.
    r.app.pad_press(1, 3, true);
    r.out.settle();
    r.run(5 * BEAT)?;
    assert_eq!(r.app.pad_state(1, 0), Pad::Loaded);
    r.app.pause()?;
    // From the network one is made, launched and set, as others are.
    for id in ["launcher.automation", "launcher.alone", "launcher.set.ending"] {
        assert!(allowed(id), "{id}");
    }
    Ok(())
}

#[test]
fn everything_in_the_rows_is_reached_by_the_pointer() -> Result<()> {
    let (mut a, _, echo) = grid()?;
    let bus = Rail::Bus(echo);
    a.grid_change("One", |s| {
        s.put_sweep(bus, 1, Some(ramp(4, Param::Volume, 0., 1.)))
    })?;
    for size in SIZES {
        look(&mut a, size);
        for part in [Part::Rail(echo, 1), Part::RailLabel(echo)] {
            let h = find(&a, Grid(part));
            assert!(h.w > 20. && h.h > 12., "{part:?}");
            let (x, y) = middle(h);
            assert_eq!(a.hit(x, y).map(|h| h.action), Some(Grid(part)));
        }
    }
    // An empty one is chosen by a click, and one that is filled launched.
    a.live.desk = Some(vec![]);
    click(&mut a, Grid(Part::Rail(echo, 2)))?;
    assert_eq!((a.live.bus, a.live.slot), (Some(echo), 2));
    assert!(a.play.is_none());
    click(&mut a, Grid(Part::Rail(echo, 1)))?;
    assert!(a.play.is_some());
    a.action(Play)?;
    // Dragged along its row.
    look(&mut a, SIZES[0]);
    let from = middle(find(&a, Grid(Part::Rail(echo, 1))));
    let to = middle(find(&a, Grid(Part::Rail(echo, 3))));
    super::super::shell_tests::drag(&mut a, from, to)?;
    let s = &a.now.session;
    assert!(s.sweep(bus, 1).is_none() && s.sweep(bus, 3).is_some());
    Ok(())
}

#[test]
fn they_are_drawn_in_every_theme_and_scale() -> Result<()> {
    use crate::studio::tools::tests::all_looks;
    let (mut a, folder, echo) = grid()?;
    let pair = Rail::Bus(a.group_bus(folder).context("no bus")?);
    a.grid_change("All", |s| {
        let mut x = ramp(4, Param::Volume, 0., 1.);
        x.set_cue(|c| (c.name, c.color) = ("A name that is longer than its slot".into(), 5));
        x.end = Ending::Keep;
        s.put_sweep(Rail::Track(1), 0, Some(x.clone()))?;
        s.put_sweep(pair, 1, Some(x.clone()))?;
        x.off = true;
        s.put_sweep(Rail::Bus(echo), 2, Some(x))
    })?;
    let mut poor = all_looks(&mut a, "still");
    let mut r = Rig::new(a)?;
    r.app.launch(Some(Rail::Track(1).number()), Some(0))?;
    r.app.launch(Some(pair.number()), Some(1))?;
    r.out.settle();
    r.run(2 * BEAT)?;
    poor.extend(all_looks(&mut r.app, "playing"));
    r.app.curve_of_slot(pair, 1)?;
    poor.extend(all_looks(&mut r.app, "its curves"));
    r.app.action(Auto(envelope::Part::Do(envelope::Control::Remove)))?;
    poor.extend(all_looks(&mut r.app, "no curves"));
    assert!(poor.is_empty(), "{}", poor.join("\n"));
    r.app.pause()
}

#[test]
fn points_of_a_slot_have_random_ranges_as_those_of_a_lane() -> Result<()> {
    let mut a = studio()?;
    a.now.session.set_launch_quantum(Quantum::Quarter);
    a.now.session.use_phrases_everywhere()?;
    let row = Rail::Track(0);
    a.grid_change("One", |s| {
        s.put_sweep(row, 1, Some(ramp(8, Param::Volume, 0.5, 0.5)))
    })?;
    a.curve_of_slot(row, 1)?;
    // The arrangement shows another time, which is nothing to a slot.
    (a.start, a.span, a.cursor) = (40 * BEAT, 4 * BEAT, 40 * BEAT);
    look(&mut a, SIZES[0]);
    let spread = |a: &Studio| -> Vec<f32> {
        let x = a.now.session.sweep(row, 1).unwrap();
        x.curves[0].points.iter().map(Point::spread).collect()
    };
    assert!(why_curves(&a, "automation.range-dice").is_some(), "there is none yet");
    a.curve_key(Curves::Step(1), false)?;
    assert_eq!(a.envelope.selected, [0]);
    let steps = a.undo.len();
    a.curve_key(Curves::Range(1), false)?;
    a.curve_key(Curves::Range(1), true)?;
    let wide = spread(&a);
    assert!(wide[0] > 0.09 && wide[1] == 0., "{wide:?}");
    assert_eq!(a.undo.len(), steps + 1);
    // Its upper end is a handle, where the page draws it: at the left edge.
    look(&mut a, SIZES[0]);
    let h = find(&a, Action::Curve);
    let up = a.curve_points()[0].reach().1;
    let at = |v: f32| h.y + h.h * (1. - v);
    a.press(h.x + 1., at(up))?;
    a.motion(h.x + 1., at(up + 0.2));
    a.release()?;
    let now = spread(&a);
    assert!((now[0] - wide[0] - 0.2).abs() < 0.02, "{now:?}");
    // Other dice, and the inspector has the same rows as for a lane.
    let number = |a: &Studio| a.curve_points()[0].number();
    let old = number(&a);
    a.curve_key(Curves::Dice, false)?;
    assert!(number(&a).is_some() && number(&a) != old);
    a.inspect_refresh();
    let rows = &a.inspector.rows;
    let range = rows.iter().find(|r| r.label == "Random range").unwrap();
    assert!(range.value.starts_with('±'), "{}", range.value);
    // What the page shows while it plays is what is heard.
    a.cursor = 0;
    let mut r = Rig::new(a)?;
    r.app.grid_focus(0, 1);
    r.key(Key::Enter(false))?;
    // At the end of its curve, where nothing is drawn, all throws are alike.
    r.run(BEAT)?;
    let points = r.app.now.session.sweep(row, 1).unwrap().curves[0].points.clone();
    let first = |r: &Rig| covered(r, row, &Param::Volume).unwrap();
    let value = first(&r);
    let (low, high) = points[0].reach();
    assert!((low..=high).contains(&value) && (value - 0.5).abs() > 1e-4, "{value}");
    // Those of the whole song wait for the end of the performance, as every
    // edit of the song does. Those of the clip are heard at once.
    assert!(r.app.dice_song().is_err());
    // One throw in a thousand lands where the last one did, so there are more.
    let mut other = false;
    for n in 1..=4 {
        r.app.curve_key(Curves::Dice, false)?;
        r.out.settle();
        r.run(BEAT + n * 2_000)?;
        other |= (first(&r) - value).abs() > 1e-4;
    }
    assert!(other);
    r.app.pause()
}
/// Why a command of the automation page is refused.
fn why_curves(a: &Studio, id: &str) -> Option<&'static str> {
    a.blocked_in(commands::index(id), &[commands::Context::Curve])
}

#[test]
fn lanes_in_the_mixer_say_which_slot_moves_them() -> Result<()> {
    let mut a = studio()?;
    a.now.session.set_launch_quantum(Quantum::Quarter);
    a.now.session.use_phrases_everywhere()?;
    let (row, owner) = (Rail::Track(0), Owner::Track(0));
    a.grid_change("One", |s| {
        s.put_sweep(row, 1, Some(ramp(8, Param::Volume, 0.2, 0.2)))?;
        let lane = vec![Point::new(0, 0.6, Shape::Linear)];
        audio::automation::store(s, owner, &Param::Volume, lane)
    })?;
    a.live.slot = 1;
    let mut r = Rig::new(a)?;
    let told = |r: &Rig| r.app.live.covered_by(owner, &Param::Volume);
    assert_eq!(told(&r), None);
    near(r.app.strand_now(owner, &Param::Volume), 0.6);
    r.key(Key::Enter(false))?;
    r.run(2 * BEAT)?;
    assert_eq!(told(&r).as_deref(), Some("Slot 2"));
    assert_eq!(r.app.live.covered_by(owner, &Param::Balance), None);
    near(r.app.strand_now(owner, &Param::Volume), 0.2);
    // The lane below the strip shows it, and is told to screen readers.
    r.app.layout_show(layout::Kind::Mix)?;
    r.app.perform(commands::index("mixer.lanes"))?;
    look(&mut r.app, SIZES[0]);
    look(&mut r.app, SIZES[0]);
    let seen = &r.app.arrange.strands.seen;
    let cell = seen.iter().find(|s| s.place.cell && s.place.owner == owner);
    let cell = cell.context("no lane below the strip")?.place.clone();
    assert_eq!(cell.param, Param::Volume);
    // It has the keys like any other lane.
    r.app.strand_give(cell);
    assert!(r.app.strands_ready());
    r.app.pause()
}
