// SPDX-License-Identifier: GPL-3.0-or-later
//! What the row of devices does, while the song plays: a device is put in the
//! place of another one, goes into a container, out of it, to another track or
//! to a bus. Nobody hears a click, and what was not touched plays on.
use super::{
    automation::Owner,
    edited_tests::song,
    pool::Pool,
    reshape_tests::steepest,
    sound::{nest::Spot, Kind, Module, Patch},
    turned_tests::{blocks, hand_over},
    *,
};
use crate::session::{
    preset::rack::{Rack, Which},
    rig::Way,
    Rate,
};

const AT: u64 = 20_224;
/// How much steeper than the songs themselves the sound may get at an edit, as
/// for devices that come and go.
const STEEP: f32 = 1.3;

/// From one project to the next and back while the song plays. Says how much
/// steeper it gets there than it is anywhere else, for 1 and 4 threads.
pub fn seam(a: &Session, b: &Session, at: u64) -> Result<f32> {
    let whole = |s| tests::excerpt(s, at, 40 * BLOCK);
    let (x, y) = (steepest(&whole(a)?), steepest(&whole(b)?));
    let usual = x.max(y).max(1e-5);
    let mut worst = 0f32;
    let mut heard: Vec<Vec<f32>> = vec![];
    for threads in [1, 4] {
        let mut out = vec![];
        let mut graph = Graph::new(&a.at_own(), at, false)?;
        graph.pool = Pool::offline(threads);
        blocks(&mut graph, 12, &mut out)?;
        for to in [b, a] {
            let from = out.len();
            graph = hand_over(&mut graph, Graph::new(&to.at_own(), 0, false)?, &mut out)?;
            graph.pool = Pool::offline(threads);
            blocks(&mut graph, 12, &mut out)?;
            worst = worst.max(steepest(&out[from - 64..]) / usual);
        }
        heard.push(out);
    }
    ensure!(heard[0] == heard[1], "Several threads make another sound");
    Ok(worst)
}

fn rack(kind: Kind) -> Rack {
    let mut r = Rack::default();
    r.sound.enabled = true;
    r.sound.insert(None, Module::new(kind)).unwrap();
    r
}
fn on(s: &Session, kind: Kind) -> u16 {
    let p = &s.tracks[0].lane.sound;
    let all = (0..p.len()).filter_map(|i| p.module(i));
    all.into_iter().find(|m| m.kind == kind).unwrap().id
}
fn instead(s: &mut Session, old: Kind, new: Kind) -> Result<()> {
    let old = Which::Module(on(s, old));
    let site = (Owner::Track(0), Way::default()).into();
    s.swap_device(site, old, &rack(new), true).map(|_| ())
}
fn carry(s: &mut Session, kind: Kind, home: Option<Kind>, at: usize) -> Result<()> {
    let home = home.map(|k| (on(s, k), 0));
    let (way, id) = (Way::default(), on(s, kind));
    s.tracks[0].carry_module(way, id, way, Spot { home, at }).map(|_| ())
}

type Change = (&'static str, fn(&mut Session) -> Result<()>);
/// Of a saturator, a container with a compressor in it, and a room.
const CHANGES: [Change; 11] = [
    ("one for another", |s| instead(s, Kind::Saturator, Kind::Chorus)),
    ("one for another that is late", |s| instead(s, Kind::Saturator, Kind::DeEsser)),
    ("a room for an echo", |s| instead(s, Kind::Reverb, Kind::Echo)),
    ("a container for one of another sort", |s| instead(s, Kind::Chain, Kind::TwoWay)),
    ("inside of a container", |s| instead(s, Kind::Compressor, Kind::Eq)),
    ("into the container", |s| carry(s, Kind::Saturator, Some(Kind::Chain), 1)),
    ("the room into the container", |s| carry(s, Kind::Reverb, Some(Kind::Chain), 0)),
    ("out of the container", |s| carry(s, Kind::Compressor, None, 2)),
    ("to the other end", |s| carry(s, Kind::Saturator, None, 2)),
    ("to another track", |s| {
        let (way, id) = (Way::default(), on(s, Kind::Saturator));
        let spot = Spot { home: None, at: 0 };
        s.carry_across((Owner::Track(0), way), id, (Owner::Track(1), way), spot).map(|_| ())
    }),
    ("to a bus", |s| {
        let (way, id) = (Way::default(), on(s, Kind::Reverb));
        let (bus, spot) = (s.routing.buses[0].id, Spot { home: None, at: 0 });
        s.carry_across((Owner::Track(0), way), id, (Owner::Bus(bus), way), spot).map(|_| ())
    }),
];

#[test]
fn devices_are_replaced_and_carried_without_a_click() -> Result<()> {
    let mut s = song(Rate::FILE)?;
    s.tracks.iter_mut().for_each(|t| t.lane.volume = 0.5);
    let bus = s.routing.add("Group")?;
    s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
    let mut p = Patch { enabled: true, ..Patch::default() };
    for (i, kind) in [Kind::Saturator, Kind::Chain, Kind::Reverb].into_iter().enumerate() {
        p.insert(i.checked_sub(1), Module::new(kind))?;
    }
    p.nest(1, 0, Module::new(Kind::Compressor))?;
    s.tracks[0].lane.sound = p;
    let mut wrong = vec![];
    for (name, change) in CHANGES {
        let mut b = s.clone();
        change(&mut b).with_context(|| name)?;
        b.check_whole()?;
        let step = seam(&s, &b, AT).with_context(|| name)?;
        if step > STEEP {
            wrong.push(format!("{name}: {step:.2} times as steep"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// The track beside one whose device is replaced plays the same bits, and so
/// does a room behind that device once the change has gone through it.
#[test]
fn a_replaced_device_is_heard_by_nobody_else() -> Result<()> {
    let mut s = song(Rate::FILE)?;
    s.tracks[0].lane.mute = true;
    s.tracks[0].lane.sound = Patch { enabled: true, ..Patch::default() };
    s.tracks[0].lane.sound.insert(None, Module::new(Kind::Saturator))?;
    s.tracks[1].lane.sound = Patch { enabled: true, ..Patch::default() };
    s.tracks[1].lane.sound.insert(None, Module::new(Kind::Reverb))?;
    let mut b = s.clone();
    instead(&mut b, Kind::Saturator, Kind::Chorus)?;
    let (mut whole, mut heard) = (vec![], vec![]);
    blocks(&mut Graph::new(&s.at_own(), AT, false)?, 30, &mut whole)?;
    let mut graph = Graph::new(&s.at_own(), AT, false)?;
    for to in [&b, &s] {
        blocks(&mut graph, 8, &mut heard)?;
        graph = hand_over(&mut graph, Graph::new(&to.at_own(), 0, false)?, &mut heard)?;
    }
    blocks(&mut graph, 8, &mut heard)?;
    let n = whole.len().min(heard.len());
    assert!(n >= 24 * BLOCK && whole[..n] == heard[..n]);
    Ok(())
}
