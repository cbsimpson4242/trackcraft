// SPDX-License-Identifier: GPL-3.0-or-later
//! Every edit while the song plays makes the mix again. Nobody hears that: each
//! device, insert and patch goes on with all that it holds, to the bit, on a
//! track, on a bus and inside of a container.
use super::{
    edited_tests::song,
    sound::{Kind, Module, Patch},
    turned_tests::{blocks, hand_over},
    *,
};
use crate::session::{Device, Rate};

const AT: u64 = 20_224;
const PARTS: usize = 40;

/// A bar of the song as it is played, and how far off it is at the most if it
/// goes over to `next` twice on the way.
fn apart(s: &Session, next: &Session) -> Result<f32> {
    let (mut whole, mut heard) = (vec![], vec![]);
    let mut graph = Graph::new(&s.at_own(), AT, false)?;
    blocks(&mut graph, PARTS, &mut whole)?;
    let mut graph = Graph::new(&s.at_own(), AT, false)?;
    for to in [next, s] {
        blocks(&mut graph, PARTS / 4, &mut heard)?;
        graph = hand_over(&mut graph, Graph::new(&to.at_own(), 0, false)?, &mut heard)?;
    }
    blocks(&mut graph, PARTS / 2, &mut heard)?;
    let n = whole.len().min(heard.len());
    assert!(n > PARTS * BLOCK, "{n}");
    assert!(whole.iter().any(|x| x.abs() > 1e-6) || whole.iter().all(|x| *x == 0.));
    let pairs = whole[..n].iter().zip(&heard[..n]);
    Ok(pairs.map(|(a, b)| (a - b).abs()).fold(0., f32::max))
}
/// Somebody edits a track that is not heard.
fn elsewhere(s: &mut Session) -> Session {
    s.tracks[1].lane.mute = true;
    let mut b = s.clone();
    b.tracks[1].lane.clips[0].silent = true;
    b
}
fn sounding(kinds: &[Kind]) -> Patch {
    let mut p = Patch { enabled: true, ..Patch::default() };
    for kind in kinds {
        p.insert(None, Module::new(*kind)).unwrap();
    }
    p
}
/// Those that something outside of the program plays a part in have tests of
/// their own.
fn inside(kind: Kind) -> bool {
    let p = sounding(&[kind]);
    !matches!(kind, Kind::Plugin | Kind::Receiver) && p.valid() && !sound::handed::beyond(&p)
}
fn all(mut put: impl FnMut(&mut Session, Patch)) -> Result<()> {
    let plain = song(Rate::FILE)?;
    let mut wrong = vec![];
    for kind in Kind::ALL.into_iter().filter(|k| inside(*k)) {
        let mut s = plain.clone();
        put(&mut s, sounding(&[kind]));
        let next = elsewhere(&mut s);
        let off = apart(&s, &next)?;
        if off > 0. {
            wrong.push((kind, off));
        }
    }
    assert!(wrong.is_empty(), "{} are heard: {wrong:?}", wrong.len());
    Ok(())
}

#[test]
fn no_device_notices_an_edit_elsewhere() -> Result<()> {
    all(|s, p| s.tracks[0].lane.sound = p)
}
#[test]
fn no_device_of_a_bus_notices_an_edit_elsewhere() -> Result<()> {
    all(|s, p| {
        let bus = s.routing.add("Group").unwrap();
        s.routing.buses[0].effects = p;
        s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
    })
}
/// Also where one of several is late, so that the track is read ahead.
#[test]
fn several_devices_go_on_together() -> Result<()> {
    use Kind::*;
    for kinds in [&[Saturator, Reverb][..], &[Reverb, Saturator], &[DelayPlus, Saturator, Reverb, Compressor]] {
        let mut s = song(Rate::FILE)?;
        s.tracks[0].lane.sound = sounding(kinds);
        let next = elsewhere(&mut s);
        assert_eq!(apart(&s, &next)?, 0., "{kinds:?}");
    }
    Ok(())
}
#[test]
fn no_insert_notices_an_edit_elsewhere() -> Result<()> {
    for fx in [Fx::Filter, Fx::Drive, Fx::Delay] {
        let mut s = song(Rate::FILE)?;
        let mut d = Device::new(fx);
        d.enabled = true;
        if fx == Fx::Delay {
            d.amount = 0.07;
        }
        s.tracks[0].lane.chain = vec![d];
        let next = elsewhere(&mut s);
        assert_eq!(apart(&s, &next)?, 0., "{fx:?}");
    }
    Ok(())
}
#[test]
fn no_patch_notices_an_edit_elsewhere() -> Result<()> {
    let mut wrong = vec![];
    for i in 0..modular::PRESETS.len() {
        let p = modular::Patch::preset(i);
        let mut s = song(Rate::FILE)?;
        s.tracks[0].lane.modular = p;
        let next = elsewhere(&mut s);
        match apart(&s, &next) {
            Ok(0.) => {}
            Ok(off) => wrong.push((i, format!("{off}"))),
            Err(e) => wrong.push((i, e.to_string())),
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    Ok(())
}
/// A chord that is held goes on, and is not struck again.
#[test]
fn no_held_chord_notices_an_edit_elsewhere() -> Result<()> {
    let notes = vec![(0, 48, 100), (0, 55, 100), (0, 64, 100)];
    let mut chord = session::synth(120, notes, session::Voice::Sine, 0)?;
    let held = chord.lane.sequence.as_mut().context("no notes")?;
    held.notes.iter_mut().for_each(|n| n.len = 4 * session::sequence::PPQ);
    let mut wrong = vec![];
    for (i, name) in modular::PRESETS.iter().enumerate() {
        if modular::preset_is_effect(i) || modular::preset_is_notes(i) {
            continue;
        }
        let mut s = song(Rate::FILE)?;
        s.tracks[0] = chord.clone();
        s.tracks[0].lane.modular = modular::Patch::preset(i);
        let next = elsewhere(&mut s);
        let off = apart(&s, &next)?;
        if off > 0. {
            wrong.push((name, off));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    Ok(())
}
