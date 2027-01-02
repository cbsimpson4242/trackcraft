// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{
        automation::{Response, Tone},
        sound,
    },
    bridge::Tab,
};

const PAGE: Action = Action::Tab(Tab::Tools(10));
fn graph() -> Hit {
    Hit {
        action: Curve,
        x: 0.,
        y: 0.,
        w: 800.,
        h: 200.,
    }
}
pub(super) fn app() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.keyboard(PAGE)?;
    a.snap = false;
    a.hits = vec![graph()];
    Ok(a)
}
pub(super) fn keys(a: &mut Studio, list: &[Key]) -> Result<()> {
    list.iter().try_for_each(|k| a.curve_key(*k, false))
}
pub(super) fn lane(a: &Studio, owner: Owner, p: &Param) -> Vec<Point> {
    auto::points(&a.now.session, owner, p).expect("a curve")
}
fn times(p: &[Point]) -> Vec<u64> {
    p.iter().map(|p| p.at).collect()
}
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-3, "{a} is not {b}");
}
pub(super) const TRACK: Owner = Owner::Track(0);

#[test]
fn edit_move_delete_undo() -> Result<()> {
    let mut a = app()?;
    a.press(200., 50.)?;
    a.release()?;
    let gain = |a: &Studio| a.now.session.tracks[0].lane.automation.clone();
    assert_eq!(gain(&a), [(a.span / 4, 1.5)]);
    a.press(200., 50.)?;
    a.motion(400., 100.);
    a.release()?;
    assert_eq!(gain(&a), [(a.span / 2, 1.)]);
    assert_eq!(a.undo.len(), 2);
    // A click on a point only selects it.
    a.press(400., 100.)?;
    a.release()?;
    assert_eq!((a.undo.len(), a.envelope.selected.len()), (2, 1));
    a.adjust_at(400., 100., -1)?;
    assert!(gain(&a).is_empty());
    a.action(Undo)?;
    assert_eq!(gain(&a).len(), 1);
    Ok(())
}

#[test]
fn the_pointer_selects_groups_and_bends_lines() -> Result<()> {
    let mut a = app()?;
    a.span = 800;
    let v = |t: u64, v: f32| Point::new(t, v, Shape::Linear);
    let p = vec![v(100, 0.2), v(200, 0.4), v(300, 0.6), v(600, 0.5)];
    auto::store(&mut a.now.session, TRACK, &Param::Gain, p.clone())?;
    let mods = |a: &mut Studio, shift, ctrl, alt| a.modifiers(shift, ctrl, alt);
    // A frame around the middle two, then one more by hand.
    mods(&mut a, true, false, false);
    a.press(150., 30.)?;
    a.motion(350., 190.);
    assert!(a.envelope.page.frame.is_some());
    a.release()?;
    assert_eq!(a.envelope.selected, [200, 300]);
    mods(&mut a, false, true, false);
    a.press(600., 100.)?;
    a.release()?;
    assert_eq!(a.envelope.selected, [200, 300, 600]);
    mods(&mut a, false, false, false);
    assert_eq!(a.undo.len(), 0);
    // Taking one of them takes all. The one between stays, or is replaced.
    a.press(200., 120.)?;
    a.motion(150., 100.);
    a.motion(100., 100.);
    a.release()?;
    let now = lane(&a, TRACK, &Param::Gain);
    assert_eq!(times(&now), [100, 200, 500]);
    near(now[0].value, 0.5);
    near(now[2].value, 0.6);
    assert_eq!(a.undo.len(), 1);
    a.action(Undo)?;
    assert_eq!(lane(&a, TRACK, &Param::Gain), p);
    // Alt lifts the middle of a line, whichever way it runs.
    mods(&mut a, false, false, true);
    for (x, i, t) in [(250., 1, 250), (450., 2, 450)] {
        let before = auto::value(&lane(&a, TRACK, &Param::Gain), t).unwrap();
        a.press(x, 100.)?;
        a.motion(x, 40.);
        a.release()?;
        let now = lane(&a, TRACK, &Param::Gain);
        assert!(matches!(now[i].shape, Shape::Curve(_)));
        assert!(auto::value(&now, t).unwrap() > before + 0.02);
    }
    assert!(a.press(700., 100.).is_err());
    assert_eq!(a.undo.len(), 2);
    Ok(())
}

#[test]
fn everything_on_the_graph_has_a_key() -> Result<()> {
    let mut a = app()?;
    a.cursor = 48_000;
    keys(&mut a, &[Key::Insert])?;
    a.cursor = 96_000;
    keys(
        &mut a,
        &[
            Key::Insert,
            Key::Raise(1),
            Key::Raise(1),
            Key::RaiseFine(-1),
        ],
    )?;
    let now = lane(&a, TRACK, &Param::Gain);
    assert_eq!(times(&now), [48_000, 96_000]);
    near(now[1].value, 0.519);
    // The same key again belongs to the same undo step.
    let before = a.undo.len();
    keys(&mut a, &[Key::Raise(1), Key::Raise(1), Key::Raise(1)])?;
    assert_eq!(a.undo.len(), before + 1);
    a.action(Undo)?;
    near(lane(&a, TRACK, &Param::Gain)[1].value, 0.519);
    // Choose, extend, move by the grid and finely.
    keys(&mut a, &[Key::Escape, Key::Step(-1), Key::Extend(-1)])?;
    assert_eq!(a.envelope.selected.len(), 2);
    keys(&mut a, &[Key::Shift(1), Key::ShiftFine(-1)])?;
    assert_eq!(times(&lane(&a, TRACK, &Param::Gain)), [53_952, 101_952]);
    keys(&mut a, &[Key::Stretch(1)])?;
    assert_eq!(times(&lane(&a, TRACK, &Param::Gain)), [53_952, 106_752]);
    keys(&mut a, &[Key::Grow(1)])?;
    let now = lane(&a, TRACK, &Param::Gain);
    near(now[1].value - now[0].value, 0.019 * 1.1);
    keys(&mut a, &[Key::Bend(1), Key::Bend(1)])?;
    near(lane(&a, TRACK, &Param::Gain)[0].shape.amount(), 0.1);
    // Copy to another place; what was there gives way.
    keys(&mut a, &[Key::All, Key::Copy])?;
    a.cursor = 200_000;
    keys(&mut a, &[Key::Paste])?;
    let now = lane(&a, TRACK, &Param::Gain);
    assert_eq!(times(&now), [53_952, 106_752, 200_000, 252_800]);
    assert_eq!(now[2].shape, now[0].shape);
    keys(&mut a, &[Key::Cut])?;
    assert_eq!(times(&lane(&a, TRACK, &Param::Gain)), [53_952, 106_752]);
    keys(&mut a, &[Key::All, Key::Delete])?;
    assert!(lane(&a, TRACK, &Param::Gain).is_empty());
    assert!(a.curve_key(Key::Delete, false).is_err());
    assert!(a.curve_key(Key::Step(1), false).is_err());
    Ok(())
}

#[test]
fn every_control_takes_focus_and_both_directions() -> Result<()> {
    let mut a = app()?;
    a.now.session.routing.add("Verb")?;
    // Without focus the older keys still work.
    a.keyboard(Activate(1))?;
    assert_eq!(a.envelope.mode, 1);
    a.keyboard(Activate(1))?;
    a.envelope.mode = 0;
    let mut seen = vec![];
    for _ in CONTROLS {
        a.keyboard(Focus(1))?;
        seen.push(a.envelope.focus.unwrap());
        assert!(!a.status.is_empty());
    }
    assert_eq!(seen, CONTROLS);
    a.keyboard(Focus(1))?;
    assert_eq!(a.envelope.focus, Some(Control::Owner));
    a.keyboard(Focus(-1))?;
    assert_eq!(a.envelope.focus, Some(Control::Graph));
    // Pointer and keys do the same: raise with the left, lower with the right.
    a.cursor = 1000;
    keys(&mut a, &[Key::Insert])?;
    a.cursor = 9000;
    keys(&mut a, &[Key::Insert])?;
    let part = |c| Hit {
        action: Auto(Part::Do(c)),
        ..graph()
    };
    for (c, d) in CONTROLS.into_iter().flat_map(|c| [(c, 1), (c, -1)]) {
        if matches!(c, Control::Range | Control::Dice) {
            // A range belongs to the selected points.
            keys(&mut a, &[Key::All])?;
        }
        a.hits = vec![part(c)];
        let r = if d > 0 {
            a.press(5., 5.)
        } else {
            a.adjust_at(5., 5., d)
        };
        // Only learning and new dice need something that is not here.
        let lacks = matches!(c, Control::Learn | Control::Dice);
        assert!(r.is_ok() || lacks, "{c:?} {d}: {r:?}");
        a.release()?;
        crate::studio::shell_tests::go_on(&mut a)?;
        a.curve_refresh();
        a.envelope.finder = None;
        if lane(&a, TRACK, &Param::Gain).is_empty() {
            a.action(Undo)?;
        }
    }
    let gain = lane(&a, TRACK, &Param::Gain);
    a.envelope.selected.clear();
    a.envelope.param = Param::Gain;
    a.envelope.bus = None;
    let shapes = ["Hold", "Curve", "S-shape", "Linear", "S-shape"];
    for (n, want) in shapes.iter().enumerate() {
        a.curve_control(Control::Shape, if n < 4 { 1 } else { -1 })?;
        a.curve_refresh();
        assert_eq!(a.curve_page().shape, *want, "after {gain:?}");
    }
    Ok(())
}

#[test]
fn the_chooser_filters_adds_and_removes_curves() -> Result<()> {
    let mut a = app()?;
    // The instrument of the notes has curves as well once they are in clips.
    a.now.session = a.now.session.phrased()?;
    a.now.session.tracks[0].lane.sound = sound::Patch::preset(2);
    let bus = a.now.session.routing.add("Verb")?;
    keys(&mut a, &[Key::Choose])?;
    assert!(a.choosing());
    a.curve_refresh();
    let all = a.curve_page().chooser.as_ref().unwrap().items.len();
    assert!(all > 30);
    a.choose_text("rev")?;
    a.choose_text("ERB Size\u{7}")?;
    a.curve_refresh();
    let c = a.curve_page().chooser.clone().unwrap();
    assert_eq!((c.filter.as_str(), c.items.len()), ("revERB Size", 1));
    assert_eq!(
        (c.items[0].name.as_str(), c.items[0].value.as_str()),
        ("Size", "85.0%")
    );
    keys(&mut a, &[Key::Adjust(1)])?;
    assert!(!a.choosing());
    a.curve_refresh();
    let page = a.curve_page();
    assert_eq!((page.rows.len(), page.lane), (3, 2));
    assert_eq!(page.rows[2].name, "Sound 3 Reverb • Size");
    assert_eq!((page.value.as_str(), page.points.len()), ("85.0%", 0));
    // A step by device, clearing the filter, and a page further.
    keys(&mut a, &[Key::Choose, Key::Focus(1)])?;
    a.curve_refresh();
    let c = a.curve_page().chooser.clone().unwrap();
    assert_ne!(c.items[c.at].group, c.items[0].group);
    assert_ne!(c.items[c.at - 1].group, c.items[c.at].group);
    keys(&mut a, &[Key::Focus(-1), Key::Lane(8), Key::Lane(-3)])?;
    a.curve_refresh();
    assert_eq!(a.curve_page().chooser.as_ref().unwrap().at, 5);
    a.choose_text("nothing at all")?;
    assert!(a.curve_key(Key::Adjust(1), false).is_err());
    for _ in 0..14 {
        a.curve_key(Key::Erase, false)?;
    }
    a.curve_refresh();
    // A setting that is on the page by now can have others laid over its curve.
    let items = a.curve_page().chooser.clone().unwrap().items;
    let size = |i: &&Item| i.name.starts_with("Size ");
    let more: Vec<_> = items.iter().filter(size).map(|i| &i.name).collect();
    assert_eq!(more, ["Size ± offset", "Size × scale"]);
    assert_eq!(items.len(), all + more.len());
    keys(&mut a, &[Key::Escape])?;
    assert!(!a.choosing());
    // A bus has its own list.
    keys(&mut a, &[Key::Owner(-1)])?;
    a.curve_refresh();
    assert!(a.curve_page().owner.contains("Verb") && a.curve_page().rows.is_empty());
    keys(&mut a, &[Key::Choose, Key::Adjust(1), Key::Insert])?;
    assert_eq!(lane(&a, Owner::Bus(bus), &Param::Volume).len(), 1);
    keys(&mut a, &[Key::Owner(1), Key::Lane(-1)])?;
    // Its module gone, the curve is flagged; removed, it is gone as well.
    let at = a.now.session.tracks[0].lane.sound.len();
    for i in (0..at).rev() {
        a.now.session.tracks[0].lane.sound.remove(i);
    }
    a.curve_refresh();
    let page = a.curve_page();
    assert!(page.stale && page.rows[2].stale);
    assert_eq!(page.rows[2].name, "Sound 3 Reverb • Size");
    a.curve_control(Control::Remove, 1)?;
    a.curve_refresh();
    assert_eq!(a.curve_page().rows.len(), 2);
    a.action(Undo)?;
    a.curve_refresh();
    assert_eq!(a.curve_page().rows.len(), 3);
    // Everything is there again after the project is closed.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lanes.tcs");
    a.now.session.save(&path, false)?;
    let b = Studio::new(Some(&path))?;
    assert_eq!(b.now.session.tracks[0].lane, a.now.session.tracks[0].lane);
    assert_eq!(b.now.session.routing, a.now.session.routing);
    Ok(())
}

#[test]
fn a_control_on_any_page_opens_its_curve() -> Result<()> {
    let mut a = Studio::new(None)?;
    let bus = a.now.session.routing.add("Verb")?;
    a.now.session.tracks[1].lane.sound = sound::Patch::preset(0);
    a.modifiers(false, true, false);
    let click = |a: &mut Studio, action| -> Result<Option<Param>> {
        a.hits = vec![Hit { action, ..graph() }];
        a.press(5., 5.)?;
        a.release()?;
        let shown = a.curve_param();
        assert_eq!(a.tab, Tab::Tools(10));
        Ok(shown)
    };
    assert_eq!(click(&mut a, Volume(2))?, Some(Param::Volume));
    assert_eq!((a.now.track, a.undo.len()), (2, 1));
    assert_eq!(click(&mut a, Pan(1))?, Some(Param::Balance));
    assert_eq!(click(&mut a, Mute(1))?, Some(Param::Mute));
    assert!(!a.now.session.tracks[1].lane.mute);
    assert!(matches!(
        click(&mut a, Amount(1))?,
        Some(Param::Insert { fx: Fx::Drive, .. })
    ));
    // Once more only shows it.
    let count = a.undo.len();
    click(&mut a, Amount(1))?;
    assert_eq!(a.undo.len(), count);
    // Tool pages: each control that sets a parameter knows which.
    let mut found = vec![];
    for (page, routes) in [(3, false), (5, false), (5, true), (6, false), (11, false)] {
        for sub in 0..5 {
            for i in 0..16 {
                a.tab = Tab::Tools(page);
                a.routes = routes;
                // The patch as rows of controls. The canvas has its own tests.
                a.patch.list = true;
                a.refresh_tools(900.);
                if let Some((owner, p)) = a.parameter(Tool(i)) {
                    assert!(auto::info(&a.now.session, owner, &p).is_some());
                    found.push((page, sub, i, owner, p));
                }
            }
            a.modifiers(false, false, false);
            if page != 3 {
                a.adjust(0, 1)?;
            }
        }
    }
    let has = |p: Param| found.iter().any(|f| f.4 == p);
    assert!(has(Param::Volume) && found.iter().any(|f| matches!(f.4, Param::Module { .. })));
    assert!(has(Param::Sidechain(Response::Ratio)));
    assert!(found.iter().any(|f| f.3 == Owner::Bus(bus)));
    // The A key does it for the control in focus.
    a.tab = Tab::Tools(6);
    a.refresh_tools(900.);
    while a.parameter(Tool(8)).is_none() {
        a.adjust(0, 1)?;
    }
    a.panel.focus = Some(8);
    let want = a.parameter(Tool(8)).unwrap().1;
    a.action(Auto(Part::Focused))?;
    assert_eq!(a.curve_param(), Some(want));
    a.panel.focus = None;
    a.action(Auto(Part::Focused))?;
    assert!(a.choosing());
    Ok(())
}

#[test]
fn note_effect_pages_do_not_pass_for_instrument_settings() -> Result<()> {
    let mut a = app()?;
    a.midi_tool(0, 1)?;
    a.tab = Tab::Tools(3);
    let tones = |a: &Studio| {
        let all = (0..20).filter_map(|i| a.parameter(Tool(i)));
        // The groove page has settings of the song.
        let song = |x: &(Owner, Param)| matches!(x, (Owner::PROJECT, Param::Groove(_)));
        let (own, others): (Vec<_>, Vec<_>) = all.partition(song);
        assert_eq!(own.len(), 5 * usize::from(a.groove_param(4).is_some()));
        others.len()
    };
    assert_eq!(tones(&a), 2);
    // These pages have controls of their own in the same places.
    for i in 16..20 {
        a.midi_tool(i, 1)?;
        a.refresh_tools(900.);
        assert_eq!(tones(&a), 0, "page {i}");
        a.action(Action::Tab(Tab::Tools(3)))?;
        assert_eq!(tones(&a), 2);
    }
    Ok(())
}

/// A session that plays without a device, looping over its first seconds.
fn playing(cycle: bool) -> Result<(Studio, audio::Listener)> {
    let mut a = app()?;
    for t in &mut a.now.session.tracks {
        t.lane.clips.truncate(1);
        t.lane.clips[0].start = 0;
    }
    a.span = a.now.session.end();
    a.looping = cycle;
    let (p, l) = Playback::silent(&a.now.session, 0, cycle)?;
    a.play = Some(p);
    Ok((a, l))
}
fn run(a: &mut Studio, l: &mut audio::Listener, frames: usize) -> Result<()> {
    for _ in 0..frames / 800 {
        l.hear(800);
        a.tick()?;
    }
    Ok(())
}

#[test]
fn touch_writes_while_held_and_returns_in_one_undo_step() -> Result<()> {
    let (mut a, mut l) = playing(false)?;
    let ends = |v| {
        vec![
            Point::new(0, v, Shape::Linear),
            Point::new(96_000, 1., Shape::Linear),
        ]
    };
    auto::store(&mut a.now.session, TRACK, &Param::Gain, ends(0.))?;
    let before = a.now.session.tracks[0].lane.clone();
    a.envelope.mode = 1;
    run(&mut a, &mut l, 16_000)?;
    assert!(!a.envelope_writing());
    // Hold at a quarter of the range.
    a.press(100., 150.)?;
    run(&mut a, &mut l, 16_000)?;
    assert!(a.envelope_writing());
    a.release()?;
    run(&mut a, &mut l, 8000)?;
    assert!(!a.envelope_writing());
    let now = lane(&a, TRACK, &Param::Gain);
    let at = |f| auto::value(&now, f).unwrap();
    near(at(15_000), 15_000. / 96_000.);
    near(at(16_100), 0.25);
    near(at(31_900), 0.25);
    near(at(32_400), 32_400. / 96_000.);
    assert!(now.len() <= 7, "{now:?}");
    assert_eq!(a.undo.len(), 1);
    // A second touch is a pass of its own.
    a.press(100., 100.)?;
    run(&mut a, &mut l, 1600)?;
    a.release()?;
    assert_eq!(a.undo.len(), 2);
    drop(l);
    a.pause()?;
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(a.now.session.tracks[0].lane, before);
    a.action(Redo)?;
    assert_eq!(lane(&a, TRACK, &Param::Gain), now);
    Ok(())
}

#[test]
fn latch_takes_controls_of_any_page_and_is_heard_at_once() -> Result<()> {
    let (mut a, mut l) = playing(false)?;
    let statics = a.now.session.tracks[1].lane.clone();
    a.now.session.tracks[0].lane.sound = sound::Patch::preset(2);
    a.now.session.tracks[0].lane.sound.enabled = false;
    a.rebuild()?;
    a.envelope.mode = 2;
    run(&mut a, &mut l, 8000)?;
    // A fader in the mixer, of a track that is not the selected one.
    a.keyboard(Action::Tab(Tab::Mixer))?;
    assert_eq!(a.envelope.mode, 2);
    a.hits = vec![Hit {
        action: Volume(1),
        ..graph()
    }];
    a.press(50., 150.)?;
    a.motion(50., 250.);
    run(&mut a, &mut l, 8000)?;
    a.release()?;
    run(&mut a, &mut l, 8000)?;
    let volume = lane(&a, Owner::Track(1), &Param::Volume);
    let at = |f| auto::value(&volume, f).unwrap();
    near(at(4000), 0.4);
    assert!(at(16_000) < 0.1, "{volume:?}");
    // Held after letting go, and the fader itself is back.
    near(at(24_000), at(16_500));
    let mut now = a.now.session.tracks[1].lane.clone();
    now.curves.clear();
    assert_eq!(now, statics);
    a.curve_refresh();
    assert!(a.curve_page().strips[1].unwrap()[0] < 0.2);
    // Clicks on a tool page, without preparing playback again each time.
    a.sound.page = 0;
    a.keyboard(Action::Tab(Tab::Tools(6)))?;
    a.refresh_tools(900.);
    let (_, param) = a.parameter(Tool(8)).unwrap();
    let rest = auto::read(&a.now.session, TRACK, &param).unwrap();
    for _ in 0..3 {
        a.adjust(8, -1)?;
        run(&mut a, &mut l, 2400)?;
    }
    assert_eq!(auto::read(&a.now.session, TRACK, &param), Some(rest));
    let curve = lane(&a, TRACK, &param);
    let here = a.cursor - 800;
    near(a.hand_on(TRACK, &param).unwrap(), rest - 0.15);
    near(auto::value(&curve, here).unwrap(), rest - 0.15);
    near(auto::value(&curve, here - 2400).unwrap(), rest - 0.1);
    // A mute is written in steps.
    a.action(Mute(0))?;
    run(&mut a, &mut l, 4000)?;
    let mute = lane(&a, TRACK, &Param::Mute);
    assert!(mute.iter().all(|p| p.shape == Shape::Hold));
    assert_eq!(auto::value(&mute, a.cursor - 800), Some(1.));
    assert_eq!(auto::value(&mute, a.cursor - 6400), Some(0.));
    assert!(!a.now.session.tracks[0].lane.mute);
    assert_eq!(a.undo.len(), 1);
    drop(l);
    a.pause()?;
    assert!(!a.envelope_writing());
    a.action(Undo)?;
    assert!(a
        .now
        .session
        .tracks
        .iter()
        .all(|t| t.lane.curves.is_empty()));
    Ok(())
}

#[test]
fn the_groove_of_the_song_is_written_shown_and_found() -> Result<()> {
    use crate::audio::automation::lilt::Beat;
    let shuffle = Param::Groove(Beat::Shuffle);
    let (mut a, mut l) = playing(false)?;
    // The first edit of a song also moves its notes into clips.
    a.now.session.use_phrases_everywhere()?;
    a.now.session.play.groove.on = true;
    a.rebuild()?;
    a.envelope.mode = 2;
    a.open_notefx(crate::studio::midi::notefx::Page::Groove)?;
    run(&mut a, &mut l, 8000)?;
    a.refresh_tools(900.);
    // Every setting that has a lane is found from its control, and leads back.
    for (i, b) in [(4, Beat::Shuffle), (5, Beat::Step), (8, Beat::Accent), (9, Beat::Every), (10, Beat::Phase)] {
        assert_eq!(a.parameter(Tool(i)), Some((Owner::PROJECT, Param::Groove(b))));
        assert!(auto::list(&a.now.session, Owner::PROJECT).contains(&Param::Groove(b)));
    }
    let rest = a.now.session.play.groove;
    for _ in 0..3 {
        a.adjust(4, 1)?;
        run(&mut a, &mut l, 2400)?;
    }
    assert_eq!(a.now.session.play.groove, rest, "the knob stays, its curve moves");
    let curve = lane(&a, Owner::PROJECT, &shuffle);
    // Three clicks, and behind them the value that was there before.
    let top = curve.iter().rev().max_by(|a, b| a.value.total_cmp(&b.value)).unwrap();
    assert!(top.value > curve[0].value && curve.last().unwrap().value == curve[0].value, "{curve:?}");
    assert_eq!(a.undo.len(), 1);
    drop(l);
    a.pause()?;
    // The page shows where the curve has it, and the piano roll leans on that.
    a.cursor = top.at;
    let shown = a.midi_tools()[4].value.clone();
    assert!(shown.ends_with("% now"), "{shown}");
    a.roll_sync();
    assert!(a.midi.roll.groove.is_some());
    a.strand_show(Owner::PROJECT, shuffle.clone())?;
    a.strand_device(Owner::PROJECT, &shuffle)?;
    assert_eq!((a.tab, a.panel.focus), (Tab::Tools(3), Some(4)));
    // The lane that was opened, and then what was written.
    a.action(Undo)?;
    a.action(Undo)?;
    assert!(auto::points(&a.now.session, Owner::PROJECT, &shuffle).is_none_or(|p| p.is_empty()));
    assert!(!a.midi_tools()[4].value.contains("now"));
    // By hand, with nothing written, each move is one step.
    a.envelope.mode = 0;
    a.refresh_tools(900.);
    for i in [4, 5, 8, 9, 10] {
        let (was, steps) = (a.now.session.play.groove, a.undo.len());
        a.adjust(i, 1)?;
        assert_ne!(a.now.session.play.groove, was, "{i}");
        a.action(Undo)?;
        assert_eq!((a.now.session.play.groove, a.undo.len()), (was, steps));
    }
    Ok(())
}

#[test]
fn write_overwrites_the_shown_curve_from_the_start() -> Result<()> {
    let (mut a, mut l) = playing(false)?;
    let old: Vec<_> = (0..90)
        .map(|i| Point::new(i * 1000, (i % 2) as f32, Shape::Linear))
        .collect();
    auto::store(&mut a.now.session, TRACK, &Param::Volume, old.clone())?;
    a.rebuild()?;
    a.envelope.param = Param::Volume;
    a.envelope.mode = 3;
    l.hear(500);
    run(&mut a, &mut l, 24_000)?;
    // Nothing was moved, so it holds the value it began with.
    let now = lane(&a, TRACK, &Param::Volume);
    let held = auto::value(&now, 12_000).unwrap();
    assert!((1500..24_000).all(|f| auto::value(&now, f) == Some(held)));
    near(auto::value(&now, 500).unwrap(), 0.5);
    near(auto::value(&now, 40_500).unwrap(), 0.5);
    assert_eq!(a.undo.len(), 1);
    // Another project state is not written over: undo ends it all.
    drop(l);
    a.pause()?;
    a.action(Undo)?;
    assert_eq!(lane(&a, TRACK, &Param::Volume), old);
    assert_eq!(a.envelope.mode, 0);
    Ok(())
}

#[test]
fn loops_go_on_writing_from_their_beginning() -> Result<()> {
    let (mut a, mut l) = playing(true)?;
    let end = a.now.session.end() as usize;
    a.envelope.param = Param::Volume;
    auto::store(&mut a.now.session, TRACK, &Param::Volume, vec![])?;
    a.rebuild()?;
    a.envelope.mode = 2;
    l.hear(end - 4000);
    a.press(100., 40.)?;
    run(&mut a, &mut l, 2400)?;
    a.release()?;
    run(&mut a, &mut l, 6400)?;
    let now = lane(&a, TRACK, &Param::Volume);
    let at = |f: usize| auto::value(&now, f as u64).unwrap();
    near(at(end - 1700), 0.8);
    near(at(1000), 0.8);
    // Behind the hand is what was there before.
    near(at(end / 2), 0.29);
    assert_eq!(a.undo.len(), 1);
    drop(l);
    a.pause()
}

#[test]
fn a_learned_controller_moves_and_writes_any_parameter() -> Result<()> {
    let (mut a, mut l) = playing(false)?;
    a.now.session.tracks[0].lane.sound = sound::Patch::preset(2);
    a.rebuild()?;
    let find = |a: &Studio, name: &str| {
        let s = &a.now.session;
        auto::list(s, TRACK)
            .into_iter()
            .find(|p| auto::info(s, TRACK, p).unwrap().label().ends_with(name))
            .unwrap()
    };
    let size = find(&a, "Reverb • Size");
    a.automate(TRACK, size.clone())?;
    let steps = a.undo.len();
    a.midi_learned_for_test(20, TRACK, size.clone());
    // Read: the control moves, in one undo step.
    for v in [10, 20, 127] {
        a.midi_control(20, v, Duration::ZERO)?;
    }
    assert_eq!(auto::read(&a.now.session, TRACK, &size), Some(1.));
    assert_eq!(a.undo.len(), steps + 1);
    assert!(lane(&a, TRACK, &size).is_empty());
    // Touch: the curve is written at the time the message came in.
    a.envelope.mode = 1;
    run(&mut a, &mut l, 24_000)?;
    a.midi_control(20, 0, Duration::from_millis(100))?;
    run(&mut a, &mut l, 2400)?;
    let now = lane(&a, TRACK, &size);
    let at = |f| auto::value(&now, f).unwrap();
    near(at(19_000), 1.);
    near(at(19_300), 0.);
    assert_eq!(auto::read(&a.now.session, TRACK, &size), Some(1.));
    // It lets go by itself after a while.
    let until = Instant::now() + Duration::from_secs(5);
    while a.envelope_writing() {
        assert!(Instant::now() < until);
        run(&mut a, &mut l, 800)?;
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(a.undo.len(), steps + 2);
    let end = lane(&a, TRACK, &size).last().unwrap().value;
    near(end, 1.);
    // The older targets write their parameters as well.
    a.midi_control(7, 127, Duration::ZERO)?;
    run(&mut a, &mut l, 800)?;
    near(lane(&a, TRACK, &Param::Volume)[1].value, 0.5);
    // On a track without the parameter it says so and does nothing.
    a.finish_write();
    a.envelope.mode = 0;
    a.action(Select(1))?;
    let old = a.now.session.tracks[1].lane.clone();
    a.midi_control(20, 64, Duration::ZERO)?;
    assert_eq!(a.now.session.tracks[1].lane, old);
    assert!(a.status.contains("not on the selected track"));
    // Learned controllers are part of a workspace profile.
    let text = serde_json::to_string(&a.midi.map)?;
    assert!(text.contains("Param"));
    drop(l);
    a.pause()
}

#[test]
fn instrument_settings_follow_clicks_and_controllers() -> Result<()> {
    let mut a = app()?;
    a.now.session.tracks[0].lane.sequence = None;
    a.midi_tool(0, 1)?;
    let release = Param::Instrument(Tone::Release);
    let owner = Owner::Track(a.now.track);
    assert!(auto::info(&a.now.session, owner, &release).is_some());
    a.keyboard(PAGE)?;
    a.automate(owner, release.clone())?;
    keys(&mut a, &[Key::Insert, Key::Raise(1)])?;
    let media = a.now.session.tracks[a.now.track].media.clone();
    a.midi_learned_for_test(21, owner, release.clone());
    a.midi_control(21, 100, Duration::ZERO)?;
    // Rendered once, after the knob has come to rest.
    let track = a.now.track;
    assert!(std::sync::Arc::ptr_eq(
        &media,
        &a.now.session.tracks[track].media
    ));
    let until = Instant::now() + Duration::from_secs(20);
    while std::sync::Arc::ptr_eq(&media, &a.now.session.tracks[track].media) {
        assert!(Instant::now() < until, "never rendered");
        std::thread::sleep(Duration::from_millis(5));
        a.tick()?;
    }
    let v = auto::read(&a.now.session, owner, &release).unwrap();
    near(v, 100. / 127.);
    assert_eq!(lane(&a, owner, &release).len(), 1);
    Ok(())
}

#[test]
fn selecting_another_track_disarms_writing() -> Result<()> {
    let (mut a, mut l) = playing(false)?;
    let other = a.now.session.tracks[1].lane.clone();
    a.envelope.mode = 2;
    a.press(100., 20.)?;
    run(&mut a, &mut l, 1600)?;
    a.release()?;
    assert!(a.envelope_writing());
    a.hits = vec![Hit {
        action: Clip(1, 0),
        ..graph()
    }];
    a.press(5., 5.)?;
    assert!(!a.envelope_writing());
    assert_eq!(a.envelope.mode, 0);
    // Letting go would move the playhead there.
    a.drag = None;
    run(&mut a, &mut l, 1600)?;
    assert_eq!(a.now.session.tracks[1].lane, other);
    // The same by name, and for a bus.
    a.now.session.routing.add("Verb")?;
    a.envelope.mode = 2;
    a.action(Select(2))?;
    assert_eq!(a.envelope.mode, 0);
    a.envelope.mode = 2;
    keys(&mut a, &[Key::Owner(-1)])?;
    assert_eq!(a.envelope.mode, 0);
    // An edit to the arrangement ends a pass, and stays its own undo step.
    keys(&mut a, &[Key::Owner(1)])?;
    a.envelope.mode = 2;
    a.hits = vec![graph()];
    a.press(100., 20.)?;
    run(&mut a, &mut l, 1600)?;
    a.release()?;
    let steps = a.undo.len();
    a.action(Solo(3))?;
    assert!(!a.envelope_writing() && a.now.session.tracks[3].lane.solo);
    assert_eq!(a.undo.len(), steps + 1);
    drop(l);
    a.pause()
}

#[test]
fn recorded_movement_keeps_few_points_and_stays_close() {
    let mut t = record::Trail::default();
    let f = |n: u64| match n {
        0..=100 => 0.2,
        101..=300 => 0.2 + (n - 100) as f32 * 0.003,
        _ => 0.8 - ((n - 300) as f32 * 0.02).sin() * 0.3,
    };
    for n in 0..600 {
        t.push(n * 800, f(n));
        // The same time twice changes nothing.
        t.push(n * 800, 0.);
    }
    let points = t.points();
    assert!(points.len() < 45, "{}", points.len());
    for n in 0..600 {
        let v = auto::value(&points, n * 800).unwrap();
        assert!((v - f(n)).abs() < 0.0045, "{n}: {v} for {}", f(n));
    }
}

#[test]
fn a_clip_has_curves_of_its_own() -> Result<()> {
    let mut a = app()?;
    a.action(Select(1))?;
    keys(&mut a, &[Key::Owner(1)])?;
    a.curve_refresh();
    let page = a.curve_page();
    assert!(page.owner.starts_with("Clip 1 of") && page.rows.is_empty());
    let (start, end) = page.clip.unwrap();
    keys(&mut a, &[Key::Choose])?;
    a.choose_text("volume")?;
    // The mixer belongs to the track.
    assert!(a.curve_key(Key::Adjust(1), false).is_err());
    a.envelope.finder = None;
    keys(&mut a, &[Key::Choose, Key::Adjust(1)])?;
    let owner = Owner::Clip(1, 0);
    a.cursor = start + 1000;
    keys(&mut a, &[Key::Insert])?;
    a.cursor = end - 1000;
    keys(&mut a, &[Key::Insert, Key::Raise(1)])?;
    assert_eq!(
        times(&lane(&a, owner, &Param::Gain)),
        [start + 1000, end - 1000]
    );
    // Outside of the clip there is nothing to click on.
    a.hits = vec![graph()];
    assert!(a.press(1., 100.).is_err() || start == 0);
    a.release()?;
    // Splitting and duplicating keep the points with their sound.
    a.cursor = (start + end) / 2;
    a.action(Split)?;
    a.action(Duplicate)?;
    let l = &a.now.session.tracks[1].lane;
    assert!(l.clips[..3].iter().all(|c| c.curves.len() == 1));
    assert_eq!(a.now.clip, 2);
    let copy = lane(&a, Owner::Clip(1, 2), &Param::Gain);
    let half = lane(&a, Owner::Clip(1, 1), &Param::Gain);
    let by = l.clips[2].start - l.clips[1].start;
    assert_eq!(copy.len(), half.len());
    assert!(copy.iter().zip(&half).all(|(a, b)| a.at == b.at + by));
    // Removing the curve leaves an empty list again.
    a.curve_control(Control::Remove, 1)?;
    a.curve_refresh();
    assert!(a.curve_page().rows.is_empty());
    Ok(())
}

/// A bar of notes that goes round four times, from the second bar on.
fn turning() -> Result<Studio> {
    const FULL: u64 = 96_000;
    let mut seq = session::Sequence::new(120, 2);
    let note = |k: u32| session::Note {
        tick: k * session::PPQ,
        key: 60 + k as u8,
        len: 400,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    seq.notes = (0..4).map(note).collect();
    let t = session::sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])?;
    let mut s = Session {
        tracks: vec![t],
        bpm: 120.into(),
        ..Session::default()
    };
    s.use_phrases(0)?;
    let turn = session::clips::Looping::Ticks(0, session::BAR);
    s.loop_clips(&[(0, 0)], turn)?;
    let c = &mut s.tracks[0].lane.clips[0];
    (c.start, c.offset, c.len) = (FULL, 0, FULL * 4);
    let mut a = Studio::from_session(s, "Turning".into());
    a.keyboard(PAGE)?;
    a.snap = false;
    (a.start, a.span) = (0, FULL * 8);
    a.hits = vec![graph()];
    a.envelope.clip = true;
    let p = vec![
        Point::new(FULL, 0.2, Shape::Linear),
        Point::new(FULL * 3 / 2, 0.8, Shape::Linear),
    ];
    auto::store(&mut a.now.session, Owner::Clip(0, 0), &Param::Pan, p)?;
    a.envelope.param = Param::Pan;
    Ok(a)
}
#[test]
fn a_clip_that_repeats_is_edited_in_its_first_round_wherever_it_is_touched() -> Result<()> {
    const FULL: u64 = 96_000;
    let mut a = turning()?;
    let clip = Owner::Clip(0, 0);
    let now = |a: &Studio| lane(a, clip, &Param::Pan);
    a.curve_refresh();
    let all = a.envelope.page.heard.clone().expect("repeats");
    assert_eq!(all.again, Some(FULL * 2));
    assert_eq!(all.turns, [FULL * 2, FULL * 3, FULL * 4]);
    // The value under the playhead is the one that is heard.
    for round in 1..5 {
        near(a.curve_at(clip, &Param::Pan, round * FULL + FULL / 4), 0.5);
    }
    // A hundred pixels are a bar. The third round has the point in its middle.
    let y = |v: f32| 200. * (1. - v);
    a.press(350., y(0.8))?;
    assert_eq!(a.envelope.selected, [FULL * 3 / 2]);
    a.motion(375., y(0.6));
    a.release()?;
    assert_eq!(times(&now(&a)), [FULL, FULL * 7 / 4]);
    near(now(&a)[1].value, 0.6);
    assert_eq!(a.undo.len(), 1);
    a.curve_refresh();
    // No point leaves the round that it can be seen in.
    a.press(375., y(0.6))?;
    a.motion(700., y(0.6));
    a.release()?;
    assert_eq!(times(&now(&a)), [FULL, FULL * 2 - 1]);
    a.action(Undo)?;
    a.envelope.selected.clear();
    a.curve_refresh();
    // A click in the fourth round adds a point, and N does at the playhead.
    a.press(450., y(0.9))?;
    a.release()?;
    assert_eq!(times(&now(&a)), [FULL, FULL * 3 / 2, FULL * 7 / 4]);
    a.cursor = FULL * 4 + FULL / 4;
    keys(&mut a, &[Key::Insert])?;
    assert_eq!(a.envelope.selected, [FULL * 5 / 4]);
    assert_eq!(now(&a).len(), 4);
    // The point under the playhead is the one of the first round.
    a.envelope.selected.clear();
    keys(&mut a, &[Key::Raise(1), Key::Delete])?;
    assert_eq!(now(&a).len(), 3);
    a.press(449., y(0.9))?;
    a.release()?;
    a.adjust_at(450., y(0.9), -1)?;
    assert_eq!(times(&now(&a)), [FULL, FULL * 7 / 4]);
    Ok(())
}
#[test]
fn an_s_is_one_of_the_shapes_to_choose() -> Result<()> {
    let mut a = turning()?;
    a.envelope.selected = vec![96_000];
    let mut seen = vec![];
    for _ in 0..4 {
        a.curve_control(Control::Shape, 1)?;
        a.curve_refresh();
        seen.push(a.envelope.page.shape.clone());
    }
    assert_eq!(seen, ["Hold", "Curve", "S-shape", "Linear"]);
    a.curve_control(Control::Shape, -1)?;
    let first = lane(&a, Owner::Clip(0, 0), &Param::Pan)[0].shape;
    assert_eq!(first, Shape::Smooth(0.5, 0., 1.));
    Ok(())
}

#[path = "dice_tests.rs"]
mod dice_tests;
