// SPDX-License-Identifier: GPL-3.0-or-later
//! Hearing all results in turn.
use super::*;
use crate::{
    audio::preview::Phase,
    session::library::{supplied, Facet},
};
use std::collections::BTreeSet;

fn bass(a: &mut Studio) -> Result<()> {
    a.browser_panel()?;
    a.browser.filter.toggle(Facet::Category, "Bass");
    a.browser.filter.toggle(Facet::Kind, "Instrument");
    a.browser_moved();
    a.browser_ask();
    settle(a)
}
/// What plays now, which has to be something that can be played.
fn heard(a: &mut Studio) -> Result<String> {
    let show = a.browser.hear.made.take().context("nothing is heard")??;
    assert!(show.frames > 0);
    Ok(a.browser.item().context("nothing is chosen")?.id.clone())
}
fn over(a: &mut Studio) -> Result<()> {
    a.browser.hear.phase = Phase::Ended;
    a.parade_tick()
}

#[test]
fn a_category_is_heard_in_turn_and_changes_nothing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    let before = a.now.session.clone();
    bass(&mut a)?;
    let all = a.browser.count();
    let new = supplied::all().iter().filter(|s| s.category == "Bass");
    assert!(all > 40 && new.count() > 40, "{all}");
    key(&mut a, "Alt+H")?;
    assert!(a.parading());
    let mut seen = BTreeSet::from([heard(&mut a)?]);
    // While it sounds it is not hurried.
    a.browser.hear.phase = Phase::Sounding;
    a.parade_tick()?;
    assert!(a.browser.hear.made.is_none());
    // Each of them comes once, and then it is over by itself.
    while a.parading() {
        over(&mut a)?;
        if a.parading() {
            assert!(seen.insert(heard(&mut a)?), "twice");
            let name = &a.browser.item().unwrap().about.name;
            assert!(a.status.contains(name.as_str()), "{}", a.status);
        }
    }
    assert_eq!(seen.len(), all);
    assert!(a.status.contains("That was the last"), "{}", a.status);
    same(&a.now.session, &before, "changed");
    assert_eq!(steps(&a), 0);
    Ok(())
}
#[test]
fn it_ends_at_a_key_at_another_result_and_where_results_are_tried_in_place() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    bass(&mut a)?;
    key(&mut a, "Down")?;
    key(&mut a, "Alt+H")?;
    assert_eq!(a.browser.at, 1, "it begins with the chosen one");
    over(&mut a)?;
    assert_eq!(a.browser.at, 2);
    key(&mut a, "Alt+H")?;
    assert!(!a.parading() && a.status.contains('2'), "{}", a.status);
    // Whoever goes somewhere else wants to hear that.
    key(&mut a, "Alt+H")?;
    key(&mut a, "Down")?;
    a.parade_tick()?;
    assert!(!a.parading());
    // So does what is heard by its own key.
    key(&mut a, "Alt+H")?;
    a.hear_stop();
    assert!(!a.parading());
    // By pointer.
    for on in [true, false] {
        see(&mut a);
        click(&mut a, Action::Library(Part::Do(Key::All)))?;
        assert_eq!(a.parading(), on);
    }
    a.browser_close()?;
    // In place of a device each result is in the song already.
    device(&mut a, REVERB)?;
    a.browser_replace()?;
    settle(&mut a)?;
    assert!(key(&mut a, "Alt+H").is_err() || !a.parading());
    Ok(())
}
#[test]
fn what_cannot_be_heard_is_passed_over() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.browser_panel()?;
    a.browser.filter.toggle(Facet::Kind, "Automation curve");
    a.browser_moved();
    a.browser_ask();
    settle(&mut a)?;
    let _ = key(&mut a, "Alt+H");
    assert!(!a.parading(), "{}", a.status);
    Ok(())
}
/// A setting of the sampler has no sample yet. It is heard with a tone, which
/// does not come along into the project.
#[test]
fn every_sound_of_the_sampler_is_heard_without_a_sample() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    // Without clips it plays what fits the category. What swells would hardly be
    // heard in the short notes of this project.
    for t in &mut a.now.session.tracks {
        t.lane.clips.clear();
    }
    a.browser_panel()?;
    let sampler = crate::audio::instruments::Kind::Sampler;
    a.browser.filter.toggle(Facet::Device, sampler.name());
    a.browser.filter.toggle(Facet::Kind, "Instrument");
    a.browser_moved();
    a.browser_ask();
    settle(&mut a)?;
    let all = a.browser.count();
    assert!(all > 40, "{all}");
    key(&mut a, "Alt+H")?;
    let mut seen = 0;
    while a.parading() {
        seen += 1;
        let show = a.browser.hear.made.take().context("nothing is heard")??;
        let sound = crate::audio::tests::render(&show.session)?;
        let most = sound.iter().fold(0f32, |m, x| m.max(x.abs()));
        let name = &a.browser.item().context("nothing is chosen")?.about.name;
        assert!((0.01..1.).contains(&most), "{name}: {most}");
        over(&mut a)?;
    }
    assert_eq!(seen, all);
    search(&mut a, "Any floor")?;
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    let sequence = a.now.session.tracks.iter().filter_map(|t| t.sequence().ok());
    let mut patches = sequence.filter_map(|s| s.patch);
    let used = patches.find(|p| p.kind == sampler).context("it is used")?;
    assert!(used.zones.is_empty(), "the tone is only for hearing it");
    Ok(())
}
/// A modulator makes no sound of its own. It is heard on the cutoff of a filter.
#[test]
fn every_modulator_that_comes_with_the_program_is_heard() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.browser_panel()?;
    a.browser.filter.toggle(Facet::Kind, "Modulator");
    a.browser_moved();
    a.browser_ask();
    settle(&mut a)?;
    let all = a.browser.count();
    assert!(all >= 60, "{all}");
    key(&mut a, "Alt+H")?;
    let mut seen = 0;
    while a.parading() {
        seen += 1;
        let show = a.browser.hear.made.take().context("nothing is heard")??;
        let with = crate::audio::tests::render(&show.session)?;
        let mut plain = show.session.clone();
        plain.tracks[0].lane.modulation = Default::default();
        let plain = crate::audio::tests::render(&plain)?;
        let far = with.iter().zip(&plain).map(|(a, b)| (a - b).abs());
        let far = far.fold(0f32, f32::max);
        let name = &a.browser.item().context("nothing is chosen")?.about.name;
        assert!(far > 0.01, "{name}: {far}");
        assert!(with.iter().all(|x| x.abs() < 1.), "{name} clips");
        over(&mut a)?;
    }
    assert_eq!(seen, all);
    Ok(())
}
