// SPDX-License-Identifier: GPL-3.0-or-later
//! Strips say what their devices listen to, those of layers and pads as well.
use super::super::{
    super::{shell_tests::*, *},
    tests::bytes,
    unfold::tests::{drums, layered},
};
use crate::{
    audio::{
        automation::Owner,
        plugins::Tap,
        sound::{Kind, Module},
    },
    session::{listening::Who, rig::Way},
};
use mixer::{Lane, Part, Spot};

fn show(a: &mut Studio) -> Result<()> {
    a.rebuild()?;
    a.mixer_refresh();
    see(a);
    a.tick()?;
    see(a);
    Ok(())
}
/// The strip of a chain, by its place.
fn strip(a: &Studio, lane: Lane) -> usize {
    let mut all = a.mixer.strips.iter();
    all.position(|s| s.lane == lane).unwrap()
}
/// A compressor in a chain of the first track that goes by a source.
fn keyed(a: &mut Studio, way: Way, tap: Tap) -> Result<u16> {
    let l = &mut a.now.session.tracks[0].lane;
    let sound = &mut l.within_mut(way.path()).unwrap().sound;
    let mut m = Module::new(Kind::CompPlus);
    m.id = 1;
    sound.enabled = true;
    sound.modules = vec![m];
    let who = Who::Device(Owner::Track(0), way, 1);
    a.now.session.listen(who, Some(tap))?;
    show(a)?;
    Ok(1)
}
fn kick(a: &mut Studio) -> Result<Tap> {
    let i = a.now.session.tracks.len() - 1;
    a.now.session.tracks[i].lane.name = "Kick".into();
    a.now.session.source_of(Owner::Track(i))
}

#[test]
fn a_device_on_a_layer_says_what_it_listens_to() -> Result<()> {
    let mut a = layered()?;
    let tap = kick(&mut a)?;
    let cells = &a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells;
    let own = Way::default().then(cells[2].id);
    keyed(&mut a, own, tap)?;
    let plain = bytes(&a);
    // Folded up, the strip of the track lists it.
    let key = |a: &Studio, n: usize| {
        let all = a.mixer.strips[n].inserts.iter();
        all.map(|i| i.key.clone()).filter(|k| !k.is_empty()).collect::<Vec<_>>()
    };
    let top = strip(&a, Lane::Track(0));
    assert_eq!(key(&a, top), ["Kick"]);
    click(&mut a, Strip(Part::Fold(top as u16)))?;
    show(&mut a)?;
    assert_eq!(key(&a, top), [""; 0]);
    let n = strip(&a, Lane::Layer(0, own));
    assert_eq!(key(&a, n), ["Kick"]);
    // It is said by keys and to a reader, and goes with the source.
    let at = a.mixer.strips[n].inserts.iter().position(|i| !i.key.is_empty());
    a.mixer_select(n)?;
    a.mixer.spot = Spot::Insert(at.unwrap());
    a.mixer_say();
    assert!(a.status.contains("on, listens to Kick"), "{}", a.status);
    assert!(bytes(&a) == plain, "to look is no edit");
    let who = Who::Device(Owner::Track(0), own, 1);
    let early = Tap { pre: true, ..tap };
    a.now.session.listen(who, Some(early))?;
    show(&mut a)?;
    let n = strip(&a, Lane::Layer(0, own));
    assert_eq!(key(&a, n), ["Kick, before fader"]);
    a.now.session.unkey(who)?;
    show(&mut a)?;
    let n = strip(&a, Lane::Layer(0, own));
    assert_eq!(key(&a, n), [""; 0]);
    Ok(())
}

#[test]
fn a_device_on_a_pad_says_what_it_listens_to() -> Result<()> {
    let mut a = drums(true)?;
    let tap = kick(&mut a)?;
    let cells = &a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells;
    let own = Way::default().then(cells[0].id);
    keyed(&mut a, own, tap)?;
    let top = strip(&a, Lane::Track(0));
    click(&mut a, Strip(Part::Fold(top as u16)))?;
    show(&mut a)?;
    let n = strip(&a, Lane::Layer(0, own));
    let inserts = &a.mixer.strips[n].inserts;
    let k = inserts.iter().position(|i| i.key == "Kick").unwrap();
    // A click there leads to the device, whose page names the same source.
    click(&mut a, Strip(Part::Insert(n as u16, k as u16)))?;
    assert_eq!(a.source_here(), Some(Who::Device(Owner::Track(0), own, 1)));
    Ok(())
}
