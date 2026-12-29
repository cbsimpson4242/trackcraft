// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::sound::{Kind as Sound, Module},
    session::rig,
    studio::{
        nest::edits::{New, Where},
        Studio,
    },
};
use anyhow::Result;

fn named(kind: Sound, name: &str) -> Module {
    Module {
        name: name.into(),
        ..Module::new(kind)
    }
}
fn names(l: &Lane) -> Vec<String> {
    remote::places(l).into_iter().map(|p| p.1).collect()
}
fn find(l: &Lane, name: &str) -> usize {
    let all = names(l);
    let at = all.iter().position(|n| n.ends_with(name));
    at.unwrap_or_else(|| panic!("no {name} in {all:?}"))
}
/// Where a step from the device of this name leads.
fn from(l: &Lane, name: &str, way: Step) -> Option<String> {
    let to = step(l, find(l, name), way)?;
    Some(names(l)[to].clone())
}
/// Wherever one can go, one can come back.
fn all_lead_back(l: &Lane) {
    let n = names(l).len();
    for i in 0..n {
        if let Some(inside) = step(l, i, Step::Into) {
            assert_eq!(step(l, inside, Step::Out), Some(i));
            assert_eq!(depth(l, inside), depth(l, i) + 1);
        }
        for (there, back) in [(Step::Next, Step::Previous), (Step::Previous, Step::Next)] {
            if let Some(to) = step(l, i, there) {
                assert_eq!(step(l, to, back), Some(i));
                assert_eq!(depth(l, to), depth(l, i));
            }
        }
    }
    assert_eq!(step(l, n, Step::Next), None, "nothing is past the last one");
}

#[test]
fn a_cursor_goes_into_chains_out_of_them_and_beside() -> Result<()> {
    let mut a = Studio::new(None)?;
    let l = &mut a.now.session.tracks[0].lane;
    let mut layers = named(Sound::Layers, "Both");
    layers.chains = vec![["Left one", "Right one"]
        .map(|name| Module {
            name: name.into(),
            ..Module::layer(vec![named(Sound::DelayPlus, &format!("{name} echo"))])
        })
        .to_vec()];
    let mut split = named(Sound::BandSplit, "Bands");
    split.chains[0] = vec![layers];
    split.chains[2] = vec![named(Sound::Eq, "Top")];
    l.sound = Default::default();
    l.sound.insert(None, split)?;
    l.sound.insert(None, named(Sound::Eq, "Last"))?;
    let l = &a.now.session.tracks[0].lane;
    let some = |s: &str| Some(s.to_string());
    use Step::*;
    for (name, way, to) in [
        ("Bands", Into, some("Both")),
        ("Both", Into, some("Left one")),
        ("Left one", Into, some("Left one echo")),
        ("Left one echo", Into, None),
        ("Left one echo", Out, some("Left one")),
        ("Left one", Out, some("Both")),
        ("Both", Out, some("Bands")),
        ("Bands", Out, None),
        ("Left one", Next, some("Right one")),
        ("Right one", Next, None),
        ("Right one", Previous, some("Left one")),
        ("Bands", Next, some("Last")),
        ("Left one echo", NextChain, some("Right one echo")),
        ("Right one echo", PreviousChain, some("Left one echo")),
        ("Right one echo", NextChain, None),
        // The band between the two is empty and passed over.
        ("Both", NextChain, some("Top")),
        ("Left one", NextChain, some("Top")),
        ("Top", PreviousChain, some("Both")),
        ("Last", PreviousChain, None),
    ] {
        assert_eq!(from(l, name, way), to, "{name} {way:?}");
    }
    assert_eq!(depth(l, find(l, "Left one echo")), 3);
    all_lead_back(l);
    Ok(())
}

#[test]
fn layers_of_an_instrument_are_chains_as_well() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.track = 0;
    a.tree_enter()?;
    a.tree_go(Way::default(), Item::Instrument);
    a.nest_add(New::Rig(rig::Kind::Layers), Where::Around)?;
    a.nest_add(New::Layer, Where::Behind)?;
    a.nest_add(New::Module(Sound::Chorus), Where::Behind)?;
    let l = &a.now.session.tracks[0].lane;
    let places = remote::places(l);
    let rig = places.iter().position(|p| p.0 == Place::Container);
    let rig = rig.expect("a container");
    let first = step(l, rig, Step::Into).expect("the first layer has an instrument");
    let cell = |i: usize| places[i].0.split().0;
    assert_eq!(cell(first).path().len(), 1);
    let second = step(l, first, Step::NextChain).expect("there are two layers");
    assert_ne!(cell(first), cell(second));
    assert_eq!(step(l, second, Step::Out), Some(rig));
    assert_eq!(step(l, second, Step::PreviousChain), Some(first));
    // Modulators and the project have no row, and no way leads astray there.
    all_lead_back(l);
    for (place, _) in &places {
        let listed = row(l, *place).is_some();
        let own = place.split().1;
        let none = matches!(own, Place::External | Place::Modulators | Place::Project);
        assert_eq!(listed, !none, "{place:?}");
    }
    Ok(())
}
