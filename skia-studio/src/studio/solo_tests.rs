// SPDX-License-Identifier: GPL-3.0-or-later
//! Solos that end all others by a setting, and those that join them anyway.
use super::super::{mixer::Part as Of, shell_tests::*, *};
use super::*;
use crate::session::{rig::Kind, Lane as Channel};

fn solos(a: &Studio) -> Vec<usize> {
    let s = &a.now.session;
    let tracks = s.tracks.iter().map(|t| t.lane.solo);
    let all = tracks.chain(s.routing.buses.iter().map(|b| b.solo));
    let all = all.enumerate().filter(|(_, on)| *on);
    all.map(|(i, _)| i).collect()
}
fn alone(a: &mut Studio) {
    a.prefer(|s| s.solos = Solos::Alone);
}
fn with(a: &mut Studio, held: &str, what: Action) -> Result<()> {
    see(a);
    let h = find(a, what);
    hold(a, held);
    a.press(h.x + 3., h.y + 3.)?;
    a.release()?;
    hold(a, "");
    Ok(())
}

#[test]
fn each_solo_ends_the_others_if_the_setting_says_so() -> Result<()> {
    let mut a = Studio::new(None)?;
    let bus = a.now.session.routing.add("Room")?;
    let count = a.now.session.tracks.len();
    // Without it they join, as ever.
    with(&mut a, "", Solo(0))?;
    with(&mut a, "Ctrl", Solo(2))?;
    assert_eq!(solos(&a), [0, 2]);
    alone(&mut a);
    assert_eq!(solos(&a), [0, 2], "the setting itself changes no project");
    let n = steps(&a);
    // One that is on already is alone first, and ends with the next click.
    with(&mut a, "", Solo(2))?;
    assert_eq!((solos(&a), steps(&a)), (vec![2], n + 1));
    with(&mut a, "", Solo(2))?;
    assert_eq!((solos(&a), steps(&a)), (vec![], n + 2));
    with(&mut a, "", Solo(1))?;
    with(&mut a, "", Solo(3))?;
    assert_eq!(solos(&a), [3]);
    // The key joins, and takes one away again.
    with(&mut a, "Ctrl", Solo(1))?;
    assert_eq!((solos(&a), steps(&a)), (vec![1, 3], n + 5));
    with(&mut a, "Ctrl", Solo(3))?;
    assert_eq!(solos(&a), [1]);
    assert!(!a.manners.adding);
    // The same in the mixer, by pointer and keys, with buses.
    keys(&mut a, "Ctrl+2 Ctrl+End Left O")?;
    assert_eq!(solos(&a), [count]);
    assert!(a.now.session.routing.bus(bus).unwrap().solo);
    keys(&mut a, "Ctrl+Home")?;
    with(&mut a, "Ctrl", Solo(0))?;
    assert_eq!(solos(&a), [0, count]);
    keys(&mut a, "Ctrl+Home Right Shift+P")?;
    assert_eq!(solos(&a), [0, 1, count]);
    keys(&mut a, "O")?;
    assert_eq!(solos(&a), [1]);
    with(&mut a, "Shift", Solo(2))?;
    assert_eq!(solos(&a), [2]);
    // By the commands of the selected track.
    a.now.track = 0;
    a.perform(commands::index("track.solo-add"))?;
    assert_eq!(solos(&a), [0, 2]);
    a.perform(commands::index("track.solo"))?;
    assert_eq!(solos(&a), [0]);
    a.action(Undo)?;
    assert_eq!(solos(&a), [0, 2], "one step");
    Ok(())
}
#[test]
fn folders_and_safe_strips_go_with_it() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.fold_tracks(&[1, 2], "Pair")?;
    let bus = a.now.session.folders[0].bus;
    a.now.session.tracks[3].lane.routing.safe = true;
    a.rebuild()?;
    a.arrange_refresh();
    alone(&mut a);
    keys(&mut a, "Ctrl+2")?;
    see(&mut a);
    let count = a.now.session.tracks.len();
    let there = |a: &Studio| {
        let mut all = a.mixer.strips.iter();
        all.position(|s| matches!(s.lane, Lane::Folder(..)))
            .unwrap()
    };
    a.action(Solo(0))?;
    a.mixer_select(there(&a))?;
    if bus != 0 {
        keys(&mut a, "O")?;
        assert_eq!(solos(&a), [count]);
    }
    // A folder without a bus stands for what is in it.
    a.now.session.folders[0].bus = 0;
    a.mixer_refresh();
    a.mixer_select(there(&a))?;
    keys(&mut a, "O")?;
    assert_eq!(solos(&a), [1, 2]);
    a.action(Solo(0))?;
    assert_eq!(solos(&a), [0]);
    // The safe one is heard with it, and is no solo itself.
    assert!(a.now.session.tracks[3].lane.routing.safe);
    let got = render(&a.now.session)?;
    let mut plain = a.now.session.clone();
    for (i, t) in plain.tracks.iter_mut().enumerate() {
        (t.lane.solo, t.lane.mute) = (false, i != 0 && i != 3);
    }
    near(&got, &render(&plain)?, 1e-6);
    Ok(())
}
#[test]
fn other_places_with_solos_go_by_the_setting() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks[1].lane.stem = session::stemtypes::Type::parse("Bass")?;
    a.now.session.tracks[2].lane.stem = session::stemtypes::Type::parse("Bass")?;
    a.rebuild()?;
    alone(&mut a);
    a.action(Solo(0))?;
    a.now.track = 1;
    a.arrange_refresh();
    a.stem_all(stemtypes::All::Solo)?;
    assert_eq!(solos(&a), [1, 2]);
    a.stem_all(stemtypes::All::Solo)?;
    assert_eq!(solos(&a), Vec::<usize>::new());
    // A controller that puts one on or off.
    a.action(Solo(0))?;
    a.solo_set(Some(3), None, true)?;
    assert_eq!(solos(&a), [3]);
    a.solo_adding(|a| a.action(Solo(0)))?;
    a.solo_set(Some(3), None, false)?;
    assert_eq!(solos(&a), [0]);
    Ok(())
}
/// The strips of layers do the same on their page and in the mixer.
#[test]
fn layers_go_by_the_setting() -> Result<()> {
    let mut a = Studio::new(None)?;
    let seq = a.now.session.tracks[0].sequence()?;
    a.now.session.reinstrument(0, seq, vec![])?;
    let t = &mut a.now.session.tracks[0];
    t.add_rig(Way::default(), Kind::Layers, 0)?;
    for name in ["Low", "High"] {
        t.add_cell(Way::default(), None, Channel::cell(name.into()))?;
    }
    a.now.track = 0;
    a.rebuild()?;
    alone(&mut a);
    let on = |a: &Studio| -> Vec<bool> {
        let r = a.now.session.tracks[0].lane.rig.as_ref().unwrap();
        r.cells.iter().map(|c| c.lane.solo).collect()
    };
    a.open_container()?;
    let solo = |i: usize| Action::Nest(nest::Part::Strip(i, nest::page::Knob::Solo));
    with(&mut a, "", solo(0))?;
    with(&mut a, "", solo(2))?;
    assert_eq!(on(&a), [false, false, true]);
    with(&mut a, "Ctrl", solo(1))?;
    assert_eq!(on(&a), [false, true, true]);
    let id = a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[0].id;
    a.solo_inside(Lane::Layer(0, Way::default().then(id)), a.solo_ends())?;
    assert_eq!(on(&a), [true, false, false]);
    assert!(solos(&a).is_empty(), "the tracks have solos of their own");
    Ok(())
}
