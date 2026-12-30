// SPDX-License-Identifier: GPL-3.0-or-later
//! A device that goes from a layer to a bus and on to another track takes along
//! what was set for it there, and the project is whole at every stop.
use super::*;
use crate::audio::sound::{nest::Spot, Kind as Fx};
use session::rig::Way;

const HEAD: Spot = Spot { home: None, at: 0 };

/// The cutoff of a filter with this address.
fn cutoff(module: u16) -> Param {
    Param::Module {
        module,
        param: 1,
        kind: Fx::Lowpass,
    }
}
fn curve(s: &Session, owner: Owner, p: &Param) -> usize {
    automation::points(s, owner, p).map_or(0, |p| p.len())
}
/// What moves this setting: modulators that live on the device, and others.
fn moved(s: &Session, owner: Owner, way: Way, module: u16) -> (usize, usize) {
    let all = modulation::all_in(s, owner, way).unwrap();
    let to = |m: &&modulation::Modulator| {
        m.routes
            .iter()
            .any(|r| matches!(r.to, Param::Module { module: x, .. } if x == module))
    };
    let own = |m: &&modulation::Modulator| m.home == Home::Module(module);
    let (own, other): (Vec<_>, Vec<_>) = all.list.iter().filter(to).partition(own);
    (own.len(), other.len())
}

#[test]
fn a_device_takes_everything_along_from_a_layer_to_a_bus_and_a_track() -> Result<()> {
    let mut s = of(vec![
        with(
            keys(SOME, Voice::Sine)?,
            Kind::Layers,
            vec![layer("A", Voice::Saw), layer("B", Voice::Sine)],
        ),
        keys(SOME, Voice::Sine)?,
    ]);
    let hall = s.routing.add("Hall")?;
    let first = rig(&mut s).cells[0].id;
    let inside = Way::default().then(first);
    let l = &mut rig(&mut s).cells[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(Fx::Lowpass))?;
    let id = l.sound.modules[0].id;
    let track = Owner::Track(0);
    let there = cutoff(id).under(inside);
    let points = [(0, 0.2), (90_000, 0.8)].map(|p| Point::new(p.0, p.1, Shape::Linear));
    automation::store(&mut s, track, &there, points.into())?;
    s.make_block(track, &there, (24_000, 48_000))?;
    // One lives on the device, one is that of the layer, one of the track.
    for home in [Home::Module(id), Home::Track] {
        let m = modulation::Modulator::new(modulation::Kind::Lfo, home);
        let k = modulation::all_mut_in(&mut s, track, inside)
            .context("no modulators")?
            .add(m)?;
        modulation::assign_in(&mut s, track, inside, k, 0, &cutoff(id), 0.2)?;
    }
    let m = modulation::Modulator::new(modulation::Kind::Lfo, Home::Track);
    let outer = Way::default();
    let k = modulation::all_mut_in(&mut s, track, outer).context("no modulators")?;
    let k = k.add(m)?;
    modulation::assign_in(&mut s, track, outer, k, 0, &there, 0.2)?;
    s.check_whole()?;
    let count = curve(&s, track, &there);
    assert!(count >= 2 && s.shelf(track).clips.len() == 1);
    assert_eq!(moved(&s, track, inside, id), (1, 1));

    // To the bus: that of the layer comes as a copy, that of the track cannot.
    let bus = Owner::Bus(hall);
    let (new, lost) = s.carry_across((track, inside), id, (bus, Way::default()), HEAD)?;
    s.check_whole()?;
    assert_eq!(lost, 1);
    assert!(rig(&mut s).cells[0].lane.sound.modules.is_empty());
    assert_eq!(curve(&s, track, &there), 0);
    assert!(s.shelf(track).clips.is_empty());
    assert_eq!(curve(&s, bus, &cutoff(new)), count);
    assert_eq!(s.shelf(bus).clips.len(), 1);
    assert_eq!(moved(&s, bus, Way::default(), new), (1, 1));
    assert_eq!(moved(&s, track, inside, id), (0, 0));
    let lane = &s.tracks[0].lane;
    assert!(lane.modulation.list.iter().all(|m| m.routes.is_empty()));

    // On to the other track nothing is lost any more.
    let to = Owner::Track(1);
    let (last, lost) = s.carry_across((bus, Way::default()), new, (to, Way::default()), HEAD)?;
    s.check_whole()?;
    assert_eq!(lost, 0);
    assert!(s.routing.buses[0].effects.modules.is_empty());
    assert!(s.routing.buses[0].curves.is_empty() && s.shelf(bus).clips.is_empty());
    assert_eq!(curve(&s, to, &cutoff(last)), count);
    assert_eq!(moved(&s, to, Way::default(), last), (1, 1));
    assert_eq!(moved(&s, bus, Way::default(), new), (0, 0));
    // The curve says the same as it did in the layer.
    let line = automation::points(&s, to, &cutoff(last)).context("no curve")?;
    assert!((line[0].value - 0.2).abs() < 1e-6, "{line:?}");
    assert!(loud(&mix(&s, 20_000)?) > 0.);
    Ok(())
}
