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
