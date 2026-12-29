// SPDX-License-Identifier: GPL-3.0-or-later
//! The browser and the list of devices: what is chosen goes where the list is,
//! at any depth, and containers are presets like any device.
use super::*;
use crate::{
    session::{
        notefx,
        preset::{
            content::Content,
            rack::{Rack, Voice},
            Site,
        },
        rig::{Kind as Sort, Way},
        Lane,
    },
    studio::nest::{
        edits::{New, Where},
        tree::{Item as Entry, Row as Line},
        Part as Rows,
    },
};
use sound::Kind as Dev;

/// A track of notes with nothing on it, and its list of devices on show.
fn bare(dir: &Path) -> Result<Studio> {
    let mut a = open(dir)?;
    let all = &mut a.now.session.tracks;
    let notes = all.iter().position(|t| t.takes_notes());
    all.swap(0, notes.context("no track with notes")?);
    let own = a.now.session.tracks[0].sequence()?;
    let l = &mut a.now.session.tracks[0].lane;
    l.sequence = Some(own);
    l.chain.clear();
    l.sound = Default::default();
    l.sequence.as_mut().unwrap().fx = Default::default();
    a.now.track = 0;
    a.tree_enter()?;
    see(&mut a);
    Ok(a)
}
fn lane(a: &Studio, way: Way) -> &Lane {
    a.now.session.tracks[0].lane.within(way.path()).unwrap()
}
/// Use the result with this very name, from the panel.
fn take(a: &mut Studio, name: &str) -> Result<()> {
    if a.browser.shown.is_none() {
        a.browser_panel()?;
    }
    look_for(a, name)?;
    key(a, "Enter")?;
    settle(a)
}
fn look_for(a: &mut Studio, name: &str) -> Result<()> {
    search(a, name)?;
    while first(a) != name {
        let at = a.browser.at;
        key(a, "Down")?;
        assert_ne!(a.browser.at, at, "{name} is a result");
    }
    Ok(())
}
fn kinds(list: &[Module]) -> Vec<Dev> {
    list.iter().map(|m| m.kind).collect()
}
fn modules(a: &Studio, way: Way) -> &[Module] {
    &lane(a, way).sound.modules
}

#[test]
fn a_result_goes_where_the_list_is() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let top = Way::default();
    a.nest_add(New::Module(Dev::TwoWay), Where::Behind)?;
    a.nest_add(New::Module(Dev::Gain), Where::Behind)?;
    let reverb = presets::list(REVERB)[1].0;
    // Into the upper band, and then behind what is new.
    let split = modules(&a, top)[0].id;
    a.tree_go(top, Entry::Chain(split, 1));
    let before = steps(&a);
    take(&mut a, reverb)?;
    let inside = |a: &Studio| kinds(&modules(a, top)[0].chains[1]);
    assert_eq!(inside(&a), [REVERB], "{}", a.status);
    assert_eq!(steps(&a), before + 1);
    let new = modules(&a, top)[0].chains[1][0].id;
    assert_eq!(a.chosen_device().unwrap().item, Entry::Module(new));
    take(&mut a, presets::list(REVERB)[2].0)?;
    assert_eq!(inside(&a), [REVERB, REVERB]);
    assert_eq!(kinds(modules(&a, top)), [Dev::TwoWay, Dev::Gain]);
    // On the split itself it goes behind that.
    a.tree_go(top, Entry::Module(split));
    take(&mut a, reverb)?;
    assert_eq!(kinds(modules(&a, top)), [Dev::TwoWay, REVERB, Dev::Gain]);
    // Into a layer, whatever its container is.
    a.browser_close()?;
    a.tree_go(top, Entry::Module(split));
    a.nest_add(New::Module(Dev::Selector), Where::Behind)?;
    let layers = &modules(&a, top)[1];
    assert_eq!(layers.kind, Dev::Selector);
    let layer = match layers.chains[0].first() {
        Some(l) => l.id,
        None => {
            a.nest_add(New::Module(Dev::Gain), Where::Inside)?;
            modules(&a, top)[1].chains[0][0].id
        }
    };
    let had = modules(&a, top)[1].chains[0][0].chains[0].len();
    a.tree_go(top, Entry::Module(layer));
    take(&mut a, reverb)?;
    let layer = &modules(&a, top)[1].chains[0][0];
    assert_eq!(layer.chains[0].len(), had + 1);
    assert_eq!(layer.chains[0].last().unwrap().kind, REVERB);
    // What works on notes does not go among those that work on sound.
    take(&mut a, "Transpose")?;
    let fx = &lane(&a, top).sequence.as_ref().unwrap().fx;
    assert_eq!(fx.0[0].kind, notefx::Kind::Transpose, "{}", a.status);
    Ok(())
}
#[test]
fn chains_of_instruments_take_results_too() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let top = Way::default();
    a.nest_add(New::Rig(Sort::Layers), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    let cells = |a: &Studio| -> Vec<u16> {
        let rig = lane(a, top).rig.as_ref().unwrap();
        rig.cells.iter().map(|c| c.id).collect()
    };
    let ids = cells(&a);
    assert_eq!(ids.len(), 2);
    let second = top.then(ids[1]);
    // Behind the instrument of the second layer.
    a.tree_go(top, Entry::Cell(ids[1]));
    let reverb = presets::list(REVERB)[1].0;
    take(&mut a, reverb)?;
    assert_eq!(kinds(modules(&a, second)), [REVERB], "{}", a.status);
    assert!(a.status.contains(" of "), "it says which: {}", a.status);
    assert!(modules(&a, top).is_empty() && modules(&a, top.then(ids[0])).is_empty());
    // On its notes.
    a.tree_go(second, Entry::Instrument);
    take(&mut a, "Multi-note")?;
    let fx = |a: &Studio, way| lane(a, way).sequence.as_ref().unwrap().fx.0.len();
    assert_eq!((fx(&a, second), fx(&a, top)), (1, 0), "{}", a.status);
    // An instrument beside a layer is one more, right behind it.
    let name = instruments::factory(instruments::Kind::Fm)[2].name.clone();
    a.tree_go(top, Entry::Cell(ids[0]));
    take(&mut a, &name)?;
    let now = cells(&a);
    assert_eq!((now.len(), now[0], now[2]), (3, ids[0], ids[1]));
    let plays = |a: &Studio, way| {
        let q = lane(a, way).sequence.as_ref().unwrap();
        q.patch.as_ref().map(|p| p.kind)
    };
    let new = top.then(now[1]);
    assert_eq!(plays(&a, new), Some(instruments::Kind::Fm));
    // On the instrument of a layer it takes its place.
    a.tree_go(second, Entry::Instrument);
    take(&mut a, &name)?;
    assert_eq!(cells(&a), now);
    assert_eq!(plays(&a, second), Some(instruments::Kind::Fm));
    assert_eq!(kinds(modules(&a, second)), [REVERB], "the rest stays");
    // A chain with room for one instrument has that one replaced.
    let mut a = bare(dir.path())?;
    a.nest_add(New::Rig(Sort::Chain), Where::Behind)?;
    let id = lane(&a, top).rig.as_ref().unwrap().cells[0].id;
    a.tree_go(top, Entry::Cell(id));
    take(&mut a, &name)?;
    let rig = lane(&a, top).rig.as_ref().unwrap();
    assert_eq!(rig.cells.len(), 1);
    assert_eq!(plays(&a, top.then(id)), Some(instruments::Kind::Fm));
    // The browser has the containers themselves as well.
    let mut a = bare(dir.path())?;
    take(&mut a, Sort::Selector.name())?;
    let rig = lane(&a, top).rig.as_ref().context("no container")?;
    assert_eq!((rig.kind, rig.cells.is_empty()), (Sort::Selector, false));
    Ok(())
}
#[test]
fn results_are_dropped_on_rows_and_layers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let top = Way::default();
    a.nest_add(New::Rig(Sort::Layers), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    a.nest_add(New::Module(Dev::TwoWay), Where::Behind)?;
    a.tree_enter()?;
    a.browser_panel()?;
    let reverb = presets::list(REVERB)[1].0;
    look_for(&mut a, reverb)?;
    let carry = |a: &mut Studio, to: Action| -> Result<()> {
        settle(a)?;
        see(a);
        let row = a.browser.at - a.browser.top;
        let from = middle(find(a, Action::Library(Part::Row(row as u16))));
        let to = middle(find(a, to));
        a.press(from.0, from.1)?;
        a.motion(from.0 - 20., from.1);
        a.motion(to.0, to.1);
        see(a);
        a.release()?;
        settle(a)
    };
    let row = |a: &Studio, f: &dyn Fn(&Line) -> bool| {
        let i = a.tree().iter().position(f).expect("no such row");
        Action::Nest(Rows::Row(i))
    };
    let cells: Vec<u16> = {
        let rig = lane(&a, top).rig.as_ref().unwrap();
        rig.cells.iter().map(|c| c.id).collect()
    };
    let first = row(&a, &|r| r.item == Entry::Cell(cells[0]));
    carry(&mut a, first)?;
    assert_eq!(kinds(modules(&a, top.then(cells[0]))), [REVERB]);
    let band = row(&a, &|r| matches!(r.item, Entry::Chain(_, 0)));
    carry(&mut a, band)?;
    let holder = a.now.session.tracks[0].lane.lanes();
    let split = holder
        .iter()
        .flat_map(|l| &l.sound.modules)
        .find(|m| m.kind == Dev::TwoWay)
        .context("no split")?;
    assert_eq!(kinds(&split.chains[0]), [REVERB]);
    // On a strip of the container's own page.
    a.tree_go(top, Entry::Rig);
    a.tree_enter()?;
    key(&mut a, "Enter")?;
    assert!(a.container_open(), "{}", a.status);
    assert!(a.browser.shown.is_some(), "the browser stays beside it");
    carry(
        &mut a,
        Action::Nest(Rows::Strip(1, nest::page::Knob::Level)),
    )?;
    assert_eq!(kinds(modules(&a, top.then(cells[1]))).last(), Some(&REVERB));
    Ok(())
}
#[test]
fn a_device_deep_inside_is_tried_and_stepped_through() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let top = Way::default();
    a.nest_add(New::Rig(Sort::Layers), Where::Behind)?;
    let id = lane(&a, top).rig.as_ref().unwrap().cells[0].id;
    let way = top.then(id);
    a.tree_go(top, Entry::Cell(id));
    a.nest_add(New::Module(Dev::TwoWay), Where::Behind)?;
    let split = modules(&a, way)[0].id;
    a.tree_go(way, Entry::Chain(split, 0));
    a.nest_add(New::Module(REVERB), Where::Inside)?;
    let deep = |a: &Studio| modules(a, way)[0].chains[0][0].params.clone();
    let id = modules(&a, way)[0].chains[0][0].id;
    a.tree_go(way, Entry::Module(id));
    assert_eq!(
        a.device_here(),
        Some(((Owner::Track(0), way).into(), Which::Module(id)))
    );
    settle(&mut a)?;
    let mut seen = vec![deep(&a)];
    for _ in 0..3 {
        key(&mut a, "Ctrl+Alt+7")?;
        settle(&mut a)?;
        assert!(!seen.contains(&deep(&a)), "{}", a.status);
        seen.push(deep(&a));
    }
    key(&mut a, "Ctrl+Alt+6")?;
    settle(&mut a)?;
    assert_eq!(deep(&a), seen[2]);
    // For a try, and back again.
    let whole = a.now.session.clone();
    key(&mut a, "Ctrl+Shift+J")?;
    let goal = a.browser.goal.as_ref().context("no goal")?;
    assert!(goal.place.contains(" of "), "{}", goal.place);
    settle(&mut a)?;
    look_for(&mut a, presets::list(REVERB)[0].0)?;
    keys(&mut a, "Down Up")?;
    settle(&mut a)?;
    assert_ne!(deep(&a), seen[2], "{}", a.status);
    key(&mut a, "Esc")?;
    if a.browser_over() {
        key(&mut a, "Esc")?;
    }
    same(&a.now.session, &whole, "a try");
    Ok(())
}
#[test]
fn containers_are_saved_found_tried_and_used_again() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let top = Way::default();
    a.nest_add(New::Rig(Sort::Layers), Where::Behind)?;
    a.nest_add(New::Layer, Where::Behind)?;
    let name = instruments::factory(instruments::Kind::Fm)[2].name.clone();
    let id = lane(&a, top).rig.as_ref().unwrap().cells[1].id;
    a.tree_go(top.then(id), Entry::Instrument);
    take(&mut a, &name)?;
    take(&mut a, presets::list(REVERB)[1].0)?;
    a.browser_close()?;
    a.now.session.tracks[0].lane.rig.as_mut().unwrap().cells[0]
        .lane
        .volume = 0.4;
    let save = |a: &mut Studio, name: &str| -> Result<()> {
        key(a, "Ctrl+Shift+K")?;
        a.type_text(name)?;
        key(a, "Enter")?;
        // The index hears of a new file on a thread of its own.
        until(a, "in the index", |a| {
            let all = &a.browser.catalogue().items;
            all.iter().any(|i| i.about.name == name)
        })?;
        settle(a)
    };
    a.tree_go(top, Entry::Rig);
    save(&mut a, "Two of them")?;
    let mine = lane(&a, top).rig.clone().unwrap();
    // A second one, to go on to.
    a.now.session.tracks[0].lane.rig.as_mut().unwrap().cells[0].on = false;
    a.tree_go(top, Entry::Rig);
    save(&mut a, "Two, one off")?;
    let other = lane(&a, top).rig.clone().unwrap();
    // Neither of the two is where the other was: it takes its place whole.
    key(&mut a, "Ctrl+Shift+J")?;
    settle(&mut a)?;
    look_for(&mut a, "Two of them")?;
    if !a.trial_on() {
        a.trial_begin(a.browser.item().unwrap().clone())?;
        settle(&mut a)?;
    }
    let plain = |r: &session::rig::Rig| {
        let one = |c: &session::rig::Cell| {
            let q = c.lane.sequence.as_ref().unwrap();
            let own = q.patch.as_ref().map(|p| (p.kind, p.values().to_vec()));
            (c.on, c.lane.volume, own, kinds(&c.lane.sound.modules))
        };
        (r.kind, r.cells.iter().map(one).collect::<Vec<_>>())
    };
    let now = |a: &Studio| plain(lane(a, top).rig.as_ref().unwrap());
    assert!(now(&a) == plain(&mine), "{}", a.status);
    key(&mut a, "Enter")?;
    settle(&mut a)?;
    assert!(now(&a) == plain(&mine));
    a.tree_go(top, Entry::Rig);
    key(&mut a, "Ctrl+Alt+7")?;
    settle(&mut a)?;
    let next = now(&a);
    key(&mut a, "Ctrl+Alt+7")?;
    settle(&mut a)?;
    assert!(now(&a) != next, "{}", a.status);
    assert!([plain(&mine), plain(&other)].contains(&next));
    // On another track it takes the place of the instrument there.
    a.now.track = 1;
    let notes = a.now.session.tracks[1].takes_notes();
    take(&mut a, "Two of them")?;
    let to = a.now.track;
    assert_eq!(to == 1, notes, "{}", a.status);
    let rig = a.now.session.tracks[to].lane.rig.as_ref();
    assert!(plain(rig.context("no container")?) == plain(&mine));
    // An effect container comes with what is in it, into a chain of another.
    a.browser_close()?;
    a.now.track = 0;
    a.tree_enter()?;
    a.nest_add(New::Module(Dev::MidSide), Where::Behind)?;
    let at = a.chosen_device().unwrap();
    let Entry::Module(outer) = at.item else {
        panic!("{at:?}");
    };
    a.tree_go(at.way, Entry::Chain(outer, 1));
    a.nest_add(New::Module(Dev::Gain), Where::Inside)?;
    a.tree_go(at.way, Entry::Module(outer));
    save(&mut a, "Sides only")?;
    a.tree_go(at.way, Entry::Chain(outer, 0));
    take(&mut a, "Sides only")?;
    let m = modules(&a, at.way).iter().find(|m| m.id == outer).unwrap();
    assert_eq!(kinds(&m.chains[0]), [Dev::MidSide], "{}", a.status);
    assert_eq!(kinds(&m.chains[0][0].chains[1]), [Dev::Gain]);
    let content: Site = (Owner::Track(0), at.way).into();
    let rack = a.now.session.rack(content, Which::Module(outer))?;
    assert!(matches!(
        Content::Rack(Kind::Device, Box::new(rack)).rack(),
        Some(r) if !matches!(r.voice, Some(Voice::Collected(..)))
    ));
    Ok(())
}
#[test]
fn devices_from_the_list_begin_with_the_defaults_too() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let top = Way::default();
    a.nest_add(New::Module(Dev::Gain), Where::Behind)?;
    let id = modules(&a, top)[0].id;
    let own = {
        let m = &mut a.now.session.tracks[0].lane.sound.modules[0];
        m.params[0] = Dev::Gain.specs()[0].step(m.params[0], 1, false);
        m.params.clone()
    };
    a.tree_go(top, Entry::Module(id));
    a.perform(commands::index("preset.default"))?;
    settle(&mut a)?;
    a.nest_add(New::Module(Dev::TwoWay), Where::Behind)?;
    let Entry::Module(split) = a.chosen_device().unwrap().item else {
        panic!("no split");
    };
    a.tree_go(top, Entry::Chain(split, 1));
    a.nest_add(New::Module(Dev::Gain), Where::Inside)?;
    let m = modules(&a, top).iter().find(|m| m.id == split).unwrap();
    assert_eq!(m.chains[1][0].params, own);
    // A container of instruments always begins empty, and says so.
    a.nest_add(New::Rig(Sort::Layers), Where::Behind)?;
    a.tree_go(top, Entry::Rig);
    let why = a.perform(commands::index("preset.default")).unwrap_err();
    assert!(why.to_string().contains("empty"), "{why}");
    Ok(())
}

/// Presets that bring wavetables along are tried and left again without a
/// trace. What is taken has its table once, in a layer too.
#[test]
fn trying_presets_with_wavetables_leaves_none_behind() -> Result<()> {
    use crate::audio::{instruments::Kind as Inst, wavetable::Own};
    let dir = tempfile::tempdir()?;
    let mut a = bare(dir.path())?;
    let pcm: Vec<f32> = (0..150 * 1024)
        .map(|i| ((i % 1024) as f32 / 512. - 1.) * (1. - (i / 1024) as f32 / 300.))
        .collect();
    let names = ["Own table one", "Own table two", "Own table three"];
    for (k, name) in names.into_iter().enumerate() {
        // The first two have the same cycles.
        let from = if k < 2 { &pcm[..] } else { &pcm[8 * 1024..] };
        let mut p = instruments::Patch::new(Inst::Wavetable);
        p.name = name.into();
        p.waves[0] = Some(Own::new(name, from, 1024)?);
        let rack = Rack {
            voice: Some(Voice::Collected(Box::new(p), vec![])),
            ..Rack::default()
        };
        let content = Content::Rack(Kind::Instrument, Box::new(rack));
        let path = keep::path_for(&library(dir.path()), Kind::Instrument, name);
        keep::write(&path, About::named(name), &content, false)?;
    }
    a.browser.library.as_ref().unwrap().again();
    until(&mut a, "found", |a| {
        let all = &a.browser.catalogue().items;
        names.iter().all(|n| all.iter().any(|i| i.about.name == *n))
    })?;
    let id = {
        a.tree_go(Way::default(), Entry::Instrument);
        a.nest_wrap(New::Rig(Sort::Layers))?;
        a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[0].id
    };
    let way = Way::new(&[id]);
    let before = a.now.session.clone();
    a.tree_go(way, Entry::Instrument);
    key(&mut a, "Ctrl+Shift+J")?;
    settle(&mut a)?;
    for name in names {
        look_for(&mut a, name)?;
        if !a.trial_on() {
            key(&mut a, "Down")?;
            key(&mut a, "Up")?;
        }
        settle(&mut a)?;
        assert!(a.trial_on(), "{name}: {}", a.status);
        assert_eq!(a.now.session.waves().len(), 1, "{name}");
        assert!(a.truth().waves().is_empty());
    }
    key(&mut a, "Esc")?;
    assert!(a.now.session.waves().is_empty());
    same(&a.now.session, &before, "changed");
    // The panel takes them for good, one after another in the same place.
    for name in names {
        a.tree_go(way, Entry::Instrument);
        key(&mut a, "Ctrl+Shift+J")?;
        settle(&mut a)?;
        look_for(&mut a, name)?;
        key(&mut a, "Enter")?;
        settle(&mut a)?;
        let all = a.now.session.waves();
        assert_eq!(all.len(), 1, "{name}: {}", a.status);
        assert_eq!(all[0].name, name);
    }
    Ok(())
}
