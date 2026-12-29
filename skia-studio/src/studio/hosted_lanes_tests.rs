// SPDX-License-Identifier: GPL-3.0-or-later
//! Parameters of plug-ins in automation lanes: found and read in their own
//! words, moved by hands on both sides, and kept over whatever a plug-in does.
use super::{
    tests::{click, draw, param, play, press, project, uid, until},
    *,
};
use crate::{
    audio::{
        automation::{Point, Shape},
        plugins::{guest_tests::guest, studio_tests::studio as plugin, tests::setup},
        simulated::Output as Speakers,
    },
    studio::{
        envelope,
        shell_tests::{look, see, SIZES},
        strands::Ask,
    },
};

const FIRST: Owner = Owner::Track(0);

/// The parameter with this number of the plug-in at a spot.
fn knob(a: &Studio, spot: usize, id: u32) -> Param {
    let (seat, _, p) = a.now.session.seats()[spot];
    address(seat, p, id)
}
fn store(a: &mut Studio, p: &Param, all: &[(u64, f32)]) -> Result<()> {
    let points = all.iter().map(|x| Point::new(x.0, x.1, Shape::Linear));
    auto::store(&mut a.now.session, FIRST, p, points.collect())
}
fn with_guest(name: &str) -> Result<Studio> {
    let mut a = project(&[])?;
    hosted::insert(&mut a.now.session, FIRST, guest(name), None)?;
    a.now.session.settle_plugins();
    a.open_plugins()?;
    a.refresh_tools(900.);
    Ok(a)
}
/// One long sound that never moves, so that what a knob does to it is heard.
fn still(a: &mut Studio) -> Result<()> {
    let sound = session::create("Still".into(), |w| {
        for _ in 0..180 * RATE as u64 {
            w.write_sample(0.02f32)?;
            w.write_sample(0.02f32)?;
        }
        Ok(())
    })?;
    let first = &mut a.now.session.tracks[0];
    (first.media, first.lane.clips) = (sound.media, sound.lane.clips);
    // It is a track of audio now, and has none of the notes of the old one.
    first.lane.notes.clear();
    a.now.session.tracks[1].lane.clips.clear();
    Ok(())
}
/// How loud it is after a while.
fn level(a: &mut Studio, out: &mut Speakers) -> Result<f32> {
    let mut last = 0.;
    for _ in 0..40 {
        last = *out.play(512, Instant::now()).last().context("silent")?;
        a.tick()?;
    }
    Ok(last)
}
fn running(a: &Studio, spot: usize) -> bool {
    let i = live::find(uid(a, spot));
    i.is_some_and(|i| i.status() == Status::Running)
}
fn said(a: &Studio, words: &str) -> bool {
    let i = live::find(uid(a, 0)).expect("not running");
    let mut all = i.sayings().into_iter().map(|s| s.1);
    let last = all.rfind(|s| s.starts_with("automation 1001 "));
    last.is_some_and(|s| s.starts_with(words))
}

#[test]
fn a_plugin_is_a_group_of_the_list_and_speaks_for_itself_in_a_lane() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["many", "late"])?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "both", |a| {
        running(a, 0) && running(a, 1)
    })?;
    a.strand_choose(FIRST)?;
    let all = a.strand_list();
    let groups: Vec<&str> = all.iter().map(|x| x.1.group.as_str()).collect();
    for name in ["Many", "Late"] {
        let at: Vec<usize> = (0..groups.len())
            .filter(|i| groups[*i].contains(name))
            .collect();
        assert!(!at.is_empty(), "{name} is in no group of {groups:?}");
        // All of it is in one place, and under the plug-in's name.
        assert_eq!(at.last().unwrap() - at[0] + 1, at.len(), "{name}");
        assert!(at.iter().all(|i| groups[*i].starts_with(name)));
    }
    a.strand_find("knob 1003");
    let found = a.strand_list();
    assert_eq!(found.len(), 1, "{:?}", found.len());
    let three = knob(&a, 0, 2003);
    assert_eq!(found[0].0, three);
    a.strand_find_key(envelope::Key::Adjust(1))?;
    assert!(!a.strand_choosing());
    // Its lane has the plug-in's name and the plug-in's words.
    let (group, name) = a.strand_name(FIRST, &three);
    assert!(
        group.contains("Many") && name.contains("Knob 1003"),
        "{name}"
    );
    store(&mut a, &three, &[(0, 0.25), (96_000, 0.5)])?;
    until(&mut a, &mut Some(&mut out), "its words", |a| {
        a.strand_value(FIRST, &three, 0.25) == "0.25 units"
    })?;
    see(&mut a);
    a.strand_key(strands::Key::All)?;
    a.strand_ask(Ask::Point)?;
    let entry = a.desk.entry.as_ref().context("nothing asks")?;
    assert!(entry.text.starts_with("0.25 units @"), "{}", entry.text);
    a.desk.entry = None;
    // What is typed is given to the plug-in, which answers a little later.
    let points = |a: &Studio| -> Vec<(u64, f32)> {
        let all = auto::points(&a.now.session, FIRST, &three).unwrap();
        all.iter().map(|p| (p.at, p.value)).collect()
    };
    let steps = a.undo.labels().len();
    a.strand_typed(Ask::Point, "0.75 units @ 1.0 s")?;
    assert!(a.status.contains("Many"), "{}", a.status);
    until(&mut a, &mut Some(&mut out), "the value", |a| {
        points(a)[0].1 == 0.75
    })?;
    assert_eq!(points(&a), [(48_000, 0.75), (96_000 + 48_000, 0.75)]);
    assert_eq!(a.undo.labels().len(), steps + 1);
    a.action(Action::Undo)?;
    assert_eq!(points(&a), [(0, 0.25), (96_000, 0.5)]);
    // Words that mean nothing change nothing.
    see(&mut a);
    a.strand_key(strands::Key::All)?;
    a.strand_typed(Ask::Point, "loud")?;
    until(&mut a, &mut Some(&mut out), "a refusal", |a| {
        a.status.contains("means nothing here")
    })?;
    assert_eq!(points(&a), [(0, 0.25), (96_000, 0.5)]);
    // One with a few steps has names, and stands on one of them.
    let ten = knob(&a, 0, 1010);
    a.strand_show(FIRST, ten.clone())?;
    until(&mut a, &mut Some(&mut out), "a name", |a| {
        a.strand_value(FIRST, &ten, 0.5) == "Saw"
    })?;
    Ok(())
}

#[test]
fn marks_say_whether_a_curve_moves_its_parameter() -> Result<()> {
    let _dir = setup();
    let mut a = with_guest("knobs")?;
    let two = knob(&a, 0, 1001);
    store(&mut a, &two, &[(0, 0.5)])?;
    let mut out = play(&mut a)?;
    let mut wait = |a: &mut Studio, what: &str, words: &str| {
        until(a, &mut Some(&mut out), what, |a| {
            running(a, 0) && said(a, words)
        })
    };
    wait(&mut a, "playing", "automation 1001 2")?;
    a.strand_power(FIRST, &two)?;
    wait(&mut a, "switched off", "automation 1001 1")?;
    a.strand_power(FIRST, &two)?;
    wait(&mut a, "on again", "automation 1001 2")?;
    a.strand_listen(FIRST)?;
    wait(&mut a, "nobody listens", "automation 1001 1")?;
    a.strand_listen(FIRST)?;
    wait(&mut a, "read again", "automation 1001 2")?;
    a.strand_hand(FIRST, two.clone());
    wait(&mut a, "overridden", "automation 1001 4")?;
    a.strand_return(FIRST, None)?;
    wait(&mut a, "handed back", "automation 1001 2")?;
    Ok(())
}

#[test]
fn a_hand_in_the_window_of_a_plugin_wins_over_the_curve() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["hand"])?;
    still(&mut a)?;
    let turned = knob(&a, 0, 1001);
    store(&mut a, &turned, &[(0, 0.2)])?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
    let i = live::find(uid(&a, 0)).context("not running")?;
    let curve = level(&mut a, &mut out)?;
    assert!(curve > 0.01, "{curve}");
    // The plug-in turns its own knob, as somebody in its window would.
    i.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "a hand", |a| {
        a.now.session.shelf(FIRST).held.contains(&turned) && a.hosted.held.is_empty()
    })?;
    until(&mut a, &mut Some(&mut out), "where it let go", |a| {
        param(a, 0, 1001) == 5.9
    })?;
    // It stays there, and the curve is as it was.
    let hand = level(&mut a, &mut out)?;
    assert!((hand / curve - 5.9 / 2.).abs() < 1e-3, "{hand} {curve}");
    assert_eq!(param(&a, 0, 1001), 5.9);
    assert_eq!(i.values().get(&1001), Some(&5.9));
    let points = auto::points(&a.now.session, FIRST, &turned).unwrap();
    assert!(points.len() == 1 && points[0].value == 0.2, "{points:?}");
    // Handed back, the curve has it again.
    a.strand_return_all()?;
    assert!((level(&mut a, &mut out)? / curve - 1.).abs() < 1e-3);
    Ok(())
}

/// Whoever turns a knob keeps another tempo off, but not for ever.
#[test]
fn a_plugin_that_goes_lets_go_of_its_knobs() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["hand"])?;
    still(&mut a)?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
    live::find(uid(&a, 0)).context("gone")?.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "a hand", |a| a.holding())?;
    let (seat, _, p) = a.now.session.seats()[0];
    let name = p.name();
    a.plugin_remove(seat, &name)?;
    assert!(!a.holding());
    Ok(())
}

#[test]
fn what_a_plugin_turns_is_written_by_the_mode_of_its_track() -> Result<()> {
    let _dir = setup();
    for (own, other, writes) in [(0, 2, false), (1, 0, true), (2, 0, true)] {
        let mut a = project(&["hand"])?;
        still(&mut a)?;
        let turned = knob(&a, 0, 1001);
        a.strand_set_mode(FIRST, own);
        a.strand_set_mode(Owner::Track(1), other);
        let mut out = play(&mut a)?;
        until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
        // The project knows of it, or a mix made meanwhile would undo it.
        let seat = a.now.session.seats()[0].0;
        let p = a.now.session.plugin_mut(seat).context("gone")?;
        p.set(1000, 1.)?;
        live::find(uid(&a, 0)).context("gone")?.set(1000, 1.);
        if !writes {
            // Another track that writes takes nothing away from this one.
            until(&mut a, &mut Some(&mut out), "the knob", |a| {
                param(a, 0, 1001) == 5.9
            })?;
            let none = auto::points(&a.now.session, FIRST, &turned);
            assert!(none.is_none_or(|p| p.is_empty()));
            continue;
        }
        until(&mut a, &mut Some(&mut out), "a curve", |a| {
            auto::points(&a.now.session, FIRST, &turned).is_some_and(|p| p.len() > 2)
        })?;
        until(&mut a, &mut Some(&mut out), "the hand is off", |a| {
            a.hosted.held.is_empty()
        })?;
        for _ in 0..40 {
            out.play(512, Instant::now());
            a.tick()?;
        }
        // Touch ends with the hand, and latch goes on until the end.
        assert_eq!(a.envelope_writing(), own == 2, "mode {own}");
        let end = a.play.as_ref().context("over")?.position();
        a.pause()?;
        assert!(!a.envelope_writing());
        let points = auto::points(&a.now.session, FIRST, &turned).unwrap();
        let top = points.iter().map(|p| p.value).fold(0., f32::max);
        assert!((top - 0.59).abs() < 0.011, "{top}");
        let last = auto::value(&points, end.saturating_sub(4_800)).unwrap();
        let want = if own == 2 { 0.59 } else { 0.1 };
        assert!((last - want).abs() < 0.011, "mode {own}: {last}");
    }
    Ok(())
}

#[test]
fn the_menu_of_a_parameter_leads_to_its_lane() -> Result<()> {
    let _dir = setup();
    let mut a = with_guest("knobs")?;
    let two = knob(&a, 0, 1001);
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
    a.refresh_tools(900.);
    while tests::value(&a, "Page") != "Parameters" {
        click(&mut a, "Page", 1)?;
    }
    a.panel.focus = a.panel.tools.iter().position(|t| t.label == "Two");
    a.perform(commands::index("plugin.parameter-menu"))?;
    until(&mut a, &mut Some(&mut out), "a menu", |a| {
        a.desk.palette.is_some()
    })?;
    a.overlay_text("its lane");
    press(&mut a, "Enter")?;
    let shelf = a.now.session.shelf(FIRST);
    assert!(shelf.rows.iter().any(|r| r.param == two), "{}", a.status);
    assert!(a.strands_ready());
    let at = a.arrange.strands.at.clone().context("no lane")?;
    assert_eq!((at.owner, at.param), (FIRST, two));
    Ok(())
}

#[test]
fn a_plugin_with_other_parameters_keeps_its_curves_and_lanes() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["many"])?;
    let three = knob(&a, 0, 1003);
    let drawn = [(0, 0.25), (96_000, 0.5)];
    store(&mut a, &three, &drawn)?;
    a.strand_show(FIRST, three.clone())?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
    let count = |a: &Studio| a.now.session.seats()[0].2.params().len();
    let before = count(&a);
    // It has one more from then on, and says so.
    live::find(uid(&a, 0)).context("gone")?.set(1005, 1.);
    until(&mut a, &mut Some(&mut out), "one more", |a| {
        count(a) == before + 1
    })?;
    see(&mut a);
    let rows = &a.now.session.shelf(FIRST).rows;
    assert!(rows.iter().any(|r| r.param == three));
    let kept = auto::points(&a.now.session, FIRST, &three).unwrap();
    let kept: Vec<_> = kept.iter().map(|p| (p.at, p.value)).collect();
    assert_eq!(kept, drawn);
    assert!(a.now.session.reads(FIRST, &three));
    assert!(a.strand_name(FIRST, &three).1.contains("Knob 3"));
    // The new one can have a lane too.
    let new = a.now.session.seats()[0].2.params().last().unwrap().id;
    let new = knob(&a, 0, new);
    a.strand_show(FIRST, new.clone())?;
    let rows = &a.now.session.shelf(FIRST).rows;
    assert!(rows.iter().any(|r| r.param == new));
    Ok(())
}

/// A lane without a single point still belongs to one plug-in, which has the
/// same number after it was loaded again, and no other one gets that.
#[test]
fn a_lane_finds_its_plugin_after_a_crash() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["break", "late"])?;
    let how = knob(&a, 0, 1000);
    a.strand_show(FIRST, how.clone())?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
    live::find(uid(&a, 0)).context("gone")?.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "the news", |a| {
        a.status.contains("Break stopped")
    })?;
    a.plugin_reload(uid(&a, 0))?;
    until(&mut a, &mut Some(&mut out), "a new one", |a| running(a, 0))?;
    assert_eq!(knob(&a, 0, 1000), how);
    let lane = |a: &Studio| {
        let rows = &a.now.session.shelf(FIRST).rows;
        rows.iter().any(|r| r.param == how)
    };
    assert!(lane(&a) && a.strand_scale(FIRST, &how).is_some());
    // The plug-in goes. If its lane stays, the next one has another number.
    let (seat, _, p) = a.now.session.seats()[0];
    let name = p.name();
    a.plugin_remove(seat, &name)?;
    let kept = lane(&a);
    hosted::insert(&mut a.now.session, FIRST, guest("purpose"), None)?;
    let same = |s: &(Seat, bool, &Plugin)| address(s.0, s.2, 1000) == how;
    let taken = a.now.session.seats().iter().any(same);
    assert!(!(kept && taken), "another one has its lane now");
    Ok(())
}

/// A plug-in that gets other settings all by itself, as with a program, keeps
/// them where no curve is listened to. Where one is, the project keeps its own.
#[test]
fn only_a_curve_that_is_read_holds_a_parameter_back() -> Result<()> {
    let _dir = setup();
    for off in [false, true] {
        let mut a = with_guest("wishes")?;
        let level = knob(&a, 0, 1001);
        store(&mut a, &level, &[(0, 0.75)])?;
        if off {
            a.strand_power(FIRST, &level)?;
        }
        until(&mut a, &mut None, "it runs", |a| running(a, 0))?;
        assert_eq!(param(&a, 0, 1001), 1.);
        // It has another level from now on, and says that values are new.
        let steps = a.undo.labels().len();
        live::find(uid(&a, 0)).context("gone")?.set(1000, 1.);
        until(&mut a, &mut None, "its settings", |a| {
            a.undo.labels().len() > steps
        })?;
        let want = if off { 0.5 } else { 1. };
        assert_eq!(param(&a, 0, 1001), want, "off: {off}");
    }
    Ok(())
}

/// From a knob that was turned in the window of a plug-in to its lane, and from
/// there back to the plug-in, on a track and on a bus.
#[test]
fn a_lane_and_its_plugin_lead_to_each_other() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["hand"])?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it runs", |a| running(a, 0))?;
    live::find(uid(&a, 0)).context("gone")?.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "the knob", |a| {
        param(a, 0, 1001) == 5.9 && a.hosted.held.is_empty()
    })?;
    let turned = knob(&a, 0, 1001);
    a.panel.focus = None;
    press(&mut a, "Ctrl+Alt+5")?;
    let at = a.arrange.strands.at.clone().context("no lane")?;
    assert_eq!((at.owner, at.param), (FIRST, turned.clone()));
    a.play = None;
    // Many parameters lie in banks. The right one is on show.
    let bus = a.now.session.routing.add("Group")?;
    let there = Owner::Bus(bus);
    hosted::insert(&mut a.now.session, there, plugin("many"), None)?;
    a.now.session.settle_plugins();
    let (seat, _, p) = *a.now.session.seats().last().unwrap();
    let far = address(seat, p, 1123);
    for (owner, param, name) in [(FIRST, turned, "Knob"), (there, far, "Knob 123")] {
        a.strand_show(owner, param)?;
        see(&mut a);
        press(&mut a, "D")?;
        assert!(a.hosted_open(), "{name}: {}", a.status);
        a.refresh_tools(900.);
        let focus = a.panel.focus.context("nothing has the focus")?;
        assert_eq!(a.panel.tools[focus].label, name);
        assert!(a.status.contains(name), "{}", a.status);
    }
    Ok(())
}

/// Note effects are named by their places, and an old insert gets another name
/// among the sound devices. Lanes and what is off go along like the curves.
#[test]
fn lanes_go_along_when_a_plugin_gets_another_place() -> Result<()> {
    let _dir = setup();
    let mut a = project(&[])?;
    let notes = vec![(4, 40, 100)];
    a.now.session.tracks[0] = session::synth(120, notes, session::Voice::Sine, 0)?;
    for _ in 0..2 {
        a.plugin_place(FIRST, plugin("octave"), false)?;
    }
    let (first, second) = (knob(&a, 0, 1000), knob(&a, 1, 1000));
    assert!(matches!(first, Param::Player { at: 0, .. }));
    store(&mut a, &first, &[(0, 0.25)])?;
    store(&mut a, &second, &[(0, 0.75)])?;
    a.strand_show(FIRST, first.clone())?;
    a.strand_power(FIRST, &first)?;
    a.now
        .session
        .with_shelf(FIRST, |f| f.cover = Some(first.clone()));
    let lanes = |a: &Studio| {
        let f = a.now.session.shelf(FIRST);
        let rows: Vec<Param> = f.rows.iter().map(|r| r.param.clone()).collect();
        (rows, f.off.clone(), f.cover.clone())
    };
    let at = |p: &Param| (vec![p.clone()], vec![p.clone()], Some(p.clone()));
    assert_eq!(lanes(&a), at(&first));
    let seat = a.now.session.seats()[0].0;
    a.plugin_move(seat, 1)?;
    assert_eq!(lanes(&a), at(&second), "it is the second one now");
    let moved = auto::points(&a.now.session, FIRST, &second).unwrap();
    assert_eq!(moved[0].value, 0.25);
    assert!(a.now.session.reads(FIRST, &first));
    // Without the other one it is the first again, and it takes all along.
    let seat = a.now.session.seats()[0].0;
    a.plugin_remove(seat, "Octave")?;
    assert_eq!(lanes(&a), at(&first));
    let seat = a.now.session.seats()[0].0;
    a.plugin_remove(seat, "Octave")?;
    assert_eq!(lanes(&a), (vec![], vec![], None));
    a.action(Action::Undo)?;
    assert_eq!(lanes(&a), at(&first));

    // The insert of an older project moves among the devices.
    let mut a = project(&[])?;
    let old = plugin("late");
    a.now.session.tracks[0].lane.plugin = Some(old);
    a.now.session.settle_plugins();
    let own = knob(&a, 0, 1000);
    store(&mut a, &own, &[(0, 0.5)])?;
    a.strand_show(FIRST, own)?;
    let seat = a.now.session.seats()[0].0;
    a.plugin_move(seat, 1)?;
    let new = knob(&a, 0, 1000);
    assert!(matches!(new, Param::Hosted { .. }), "{new:?}");
    assert_eq!(lanes(&a).0, [new]);
    Ok(())
}

/// The page of a plug-in, the Sync pages and open lanes, one after the other in
/// one project, at both sizes.
#[test]
fn plugin_pages_sync_pages_and_lanes_share_the_window() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["many", "late"])?;
    let three = knob(&a, 0, 1003);
    store(&mut a, &three, &[(0, 0.25), (96_000, 0.5)])?;
    a.strand_show(FIRST, three)?;
    a.strand_show(FIRST, Param::Volume)?;
    for (w, h) in SIZES {
        let pages = ["go.sync", "go.sync-midi", "go.settings", "plugin.controls"];
        for id in pages {
            a.perform(commands::index(id))?;
            draw(&mut a, w as f32, h as f32)?;
            for k in 0..a.panel.tools.len() {
                let hit = a.hits.iter().find(|h| h.action == Action::Tool(k));
                let hit = hit.with_context(|| format!("{id}: {k} is not drawn"))?;
                let inside = hit.x >= 0. && hit.x + hit.w <= w as f32;
                assert!(inside && hit.y + hit.h <= h as f32, "{id}: {hit:?}");
            }
            if id == "go.settings" {
                let sync = a.panel.tools.iter().filter(|t| t.label == "Sync");
                assert_eq!(sync.count(), 1);
            }
            let lanes = a.arrange.strands.seen.len();
            look(&mut a, (w, h));
            assert_eq!(a.arrange.strands.seen.len(), lanes, "{id}");
        }
    }
    Ok(())
}
