// SPDX-License-Identifier: GPL-3.0-or-later
//! The page about how a plug-in runs, worked like a user does.
use super::{tests::*, *};
use crate::audio::plugins::{guest_tests::guest, tests::setup, Apart, Rules};

fn mixed(all: &[Plugin]) -> Result<Studio> {
    let mut a = project(&[])?;
    for p in all {
        hosted::insert(&mut a.now.session, Owner::Track(0), p.clone(), None)?;
    }
    a.now.session.settle_plugins();
    a.open_plugins()?;
    a.refresh_tools(900.);
    Ok(a)
}
fn healthy(a: &Studio) -> bool {
    let all = a.now.session.seats();
    all.iter()
        .all(|x| live::find(x.2.uid()).is_some_and(|i| i.status() == Status::Running))
}

#[test]
fn a_shared_process_is_chosen_and_what_it_takes_along_comes_back() -> Result<()> {
    let _dir = setup();
    let mut a = project(&["break", "late"])?;
    while value(&a, "Page") != "Hosting" {
        click(&mut a, "Page", 1)?;
    }
    until(&mut a, &mut None, "all of them", |a| {
        healthy(a) || value(a, "Shared with") == "Nothing"
    })?;
    assert_eq!(value(&a, "This plug-in"), "As all others");
    assert_eq!(value(&a, "All others"), "Own process");
    assert_eq!(value(&a, "Bring back"), "None stopped");
    assert!(a.stopped_refusal().is_some());
    // The choice goes round both ways, by click and by key, and is kept.
    click(&mut a, "This plug-in", -1)?;
    assert_eq!(value(&a, "This plug-in"), "Inside the program");
    assert!(a.status.contains("ends TrackCraft"), "{}", a.status);
    click(&mut a, "This plug-in", 1)?;
    let k = a.panel.tools.iter().position(|t| t.label == "All others");
    a.panel.focus = k;
    for want in [
        "One process per maker",
        "One process per track",
        "One process for all",
    ] {
        press(&mut a, "Enter")?;
        crate::studio::shell_tests::go_on(&mut a)?;
        a.refresh_tools(900.);
        assert_eq!(value(&a, "All others"), want);
    }
    assert_eq!(Rules::load().all, Apart::Together);
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "both", healthy)?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Shared with"), "Late");
    // Not under a song that plays.
    assert!(click(&mut a, "All others", 1).is_err());
    let (bad, good) = (uid(&a, 0), uid(&a, 1));
    let old = live::find(good).context("not running")?;
    live::find(bad).context("not running")?.set(1000, 1.);
    until(&mut a, &mut Some(&mut out), "the news", |a| {
        a.plugins_stopped().len() == 2
    })?;
    until(&mut a, &mut Some(&mut out), "the words", |a| {
        a.status.contains(" stopped: ")
    })?;
    assert!(a.status.starts_with("Break stopped: "), "{}", a.status);
    assert!(
        a.status.contains("Late"),
        "who else went is told: {}",
        a.status
    );
    assert!(!a.play.as_ref().unwrap().done());
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Bring back"), "2 stopped");
    a.perform(commands::index("plugin.bring-back"))?;
    until(&mut a, &mut Some(&mut out), "both again", healthy)?;
    assert!(!Arc::ptr_eq(&old, &live::find(good).unwrap()));
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Bring back"), "None stopped");
    assert_eq!(value(&a, "Shared with"), "Late");
    Ok(())
}

#[test]
fn a_reload_brings_back_the_sound_from_before_the_crash() -> Result<()> {
    let _dir = setup();
    let mut a = mixed(&[guest("memory")])?;
    let mut out = play(&mut a)?;
    until(&mut a, &mut Some(&mut out), "it", healthy)?;
    let id = uid(&a, 0);
    let i = live::find(id).unwrap();
    let state = |a: &Studio| a.now.session.seats()[0].2.clone();
    let first = state(&a);
    let steps = a.undo.labels().len();
    // It changes what no parameter tells, and dies before the project has it.
    i.set(1000, 0.25);
    while i.last(&first).is_none() {
        out.play(512, Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    i.set(1001, 1.);
    let end = Instant::now() + Duration::from_secs(30);
    while !matches!(i.status(), Status::Failed(_)) {
        out.play(512, Instant::now());
        assert!(Instant::now() < end);
    }
    a.tick()?;
    assert!(state(&a) == first);
    a.plugin_reload_now()?;
    assert!(a.status.contains("it had last"), "{}", a.status);
    assert_ne!(state(&a), first);
    assert_eq!(a.undo.labels().len(), steps + 1);
    // Its last wish was the end of it, so it stops again. The next time it gets
    // what the project had.
    until(&mut a, &mut Some(&mut out), "another crash", |a| {
        a.plugins_stopped() == [id]
    })?;
    a.plugin_reload_now()?;
    assert!(a.status.contains("before that"), "{}", a.status);
    assert!(state(&a) == first);
    until(&mut a, &mut Some(&mut out), "peace", healthy)?;
    Ok(())
}

/// The plug-in with side inputs in its other format, and the file of that.
pub(super) fn sides(folder: &std::path::Path) -> Result<(std::path::PathBuf, Plugin)> {
    use crate::audio::plugins::tests::compile_with;
    let there = compile_with(folder, "studio_vst3.c", "Studio.vst3", "-DPLAIN");
    let all = Plugin::approve_all(&there)?;
    let twin = all.into_iter().find(|p| p.name() == "Sides");
    Ok((there, twin.context("no Sides")?))
}
/// A list of plug-ins on this computer with that one alone.
pub(super) fn known(path: &std::path::Path, twin: &Plugin) -> Result<crate::audio::plugins::census::Census> {
    use crate::audio::plugins::census::{Census, Found};
    let found = Found {
        id: twin.id().into(),
        name: "Sides".into(),
        maker: "TrackCraft tests".into(),
        ..Found::default()
    };
    let mark = serde_json::json!({
        "path": path, "binary": path, "inode": 1, "size": 1,
        "modified": [1, 0], "changed": [1, 0],
    });
    let entry = serde_json::json!({ "mark": mark, "found": [found] });
    Ok(Census {
        files: vec![serde_json::from_value(entry)?],
        ..Census::default()
    })
}

/// The page shows what plays in the place that it was opened for, whichever way
/// the history goes, and not the first plug-in of the chain.
#[test]
fn the_page_stays_with_the_place_of_a_plugin_that_changes_its_format() -> Result<()> {
    let dir = setup();
    let (there, twin) = sides(&std::fs::canonicalize(dir.path())?)?;
    let mut a = project(&["late", "sides", "late"])?;
    a.hosted.census.list = known(&there, &twin)?.into();
    let seats = |a: &Studio| -> Vec<u64> {
        a.now.session.seats().iter().map(|x| x.2.uid()).collect()
    };
    let shown = |a: &Studio| a.hosted_seat().map(|x| x.2.uid());
    let before = seats(&a);
    a.show_plugin(before[1])?;
    a.perform(commands::index("plugin.exchange"))?;
    until(&mut a, &mut None, "the check", |a| seats(a) != before)?;
    let after = seats(&a);
    assert_eq!((after[0], after[2]), (before[0], before[2]));
    assert_eq!(shown(&a), Some(after[1]));
    for _ in 0..2 {
        a.action(Undo)?;
        assert_eq!((seats(&a), shown(&a)), (before.clone(), Some(before[1])));
        a.action(Redo)?;
        assert_eq!((seats(&a), shown(&a)), (after.clone(), Some(after[1])));
    }
    // The same by a jump in the history. One that stays is shown on.
    let now = a.history().1;
    a.history_jump(now - 1)?;
    assert_eq!(shown(&a), Some(before[1]));
    a.show_plugin(before[2])?;
    a.history_jump(now)?;
    assert_eq!(shown(&a), Some(after[2]));
    Ok(())
}
/// The same plug-in in the two formats that both test files have.
#[test]
fn the_other_format_takes_the_place_of_one_that_is_missing() -> Result<()> {
    let dir = setup();
    let folder = std::fs::canonicalize(dir.path())?;
    let (there, twin) = sides(&folder)?;
    let mut a = project(&["sides"])?;
    let command = |a: &mut Studio| a.perform(commands::index("plugin.exchange"));
    while value(&a, "Page") != "Hosting" {
        click(&mut a, "Page", 1)?;
    }
    // Nothing is known of another one.
    assert_eq!(value(&a, "Other format"), "Not here");
    assert!(a.twin_refusal().is_some() && click(&mut a, "Other format", 1).is_err());
    a.hosted.census.list = known(&there, &twin)?.into();
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Other format"), "VST3 is here, too");
    let first = a.now.session.seats()[0].2.clone();
    let steps = a.undo.labels().len();
    let is = |a: &Studio, id: &str| a.now.session.seats()[0].2.id() == id;
    // By command, with one step to undo.
    command(&mut a)?;
    until(&mut a, &mut None, "the check", |a| is(a, twin.id()))?;
    assert!(a.status.contains("is the VST3 one now"), "{}", a.status);
    assert_eq!(a.undo.labels().len(), steps + 1);
    a.action(Undo)?;
    assert!(is(&a, first.id()));
    // Its own file is not there. The project keeps it until somebody asks.
    a.change(|s, _, _| {
        s.hosted_mut(&mut |p| p.relocate(folder.join("Gone.clap")));
        Ok(())
    })?;
    a.refresh_tools(900.);
    assert_eq!(value(&a, "Other format"), "Use VST3, as this one is missing");
    assert!(is(&a, first.id()));
    click(&mut a, "Other format", 1)?;
    until(&mut a, &mut None, "the check", |a| is(a, twin.id()))?;
    until(&mut a, &mut None, "the plug-in", healthy)?;
    Ok(())
}
