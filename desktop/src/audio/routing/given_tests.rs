// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip of a track or bus whose key goes through devices.
use super::*;

const PRESS: Dynamics = Dynamics {
    key: Key::None,
    pre: true,
    mode: Mode::Compress,
    threshold_db: -30.,
    ratio: 4.,
    range_db: 60.,
    attack_ms: 0.1,
    release_ms: 20.,
};
fn quieter() -> Module {
    sound(Kind::Gain, &[("Gain", -12.)]).modules[0].clone()
}
fn through(inside: Vec<Module>) -> Module {
    let mut m = Module::new(Kind::ChannelKey);
    m.chains = vec![inside];
    m
}
fn put(p: &mut Patch, m: Module) {
    p.enabled = true;
    p.insert(p.len().checked_sub(1), m).unwrap();
}
/// A steady sound whose strip goes by a burst: the one of its track, or of a bus
/// that it plays to.
fn strip(bus: bool) -> Result<Session> {
    let mut s = session(&[&|_| 0.5, &|n| f32::from((4_000..6_000).contains(&n)) * 0.9])?;
    let key = track_key(&mut s, 1)?;
    s.tracks[1].lane.routing.output = Output::Off;
    let press = Dynamics { key, ..PRESS };
    if bus {
        s.tracks[0].lane.routing.output = Output::Bus(s.routing.add("Pressed")?);
        s.routing.buses[0].dynamics = press;
    } else {
        s.tracks[0].lane.routing.dynamics = press;
    }
    Ok(s)
}
fn chain(s: &mut Session, bus: bool) -> &mut Patch {
    match bus {
        true => &mut s.routing.buses[0].effects,
        false => &mut s.tracks[0].lane.sound,
    }
}
fn fall(out: &[[f32; 2]], at: usize) -> f32 {
    20. * (out[at][0] / 0.5).xlog10()
}

/// The strip goes by what comes out of the devices, to the bit as if the other
/// track had sent it like that. The gain is what the curve of the strip says.
#[test]
fn a_strip_goes_by_its_key_behind_devices() -> Result<()> {
    for bus in [false, true] {
        let plain = render(&strip(bus)?)?;
        // 0.9 is 0.915 dB below full scale.
        let want = |less: f32| -(30. - 0.915 - less) * 0.75;
        assert!((fall(&plain, 5_900) - want(0.)).abs() < 0.05);
        let mut s = strip(bus)?;
        put(&mut s.tracks[1].lane.sound, quieter());
        let sent = render(&s)?;
        assert!((fall(&sent, 5_900) - want(12.)).abs() < 0.05);
        let mut s = strip(bus)?;
        put(chain(&mut s, bus), through(vec![quieter()]));
        let here = render(&s)?;
        let first = here.iter().zip(&sent).position(|(a, b)| a != b);
        assert_eq!(first, None, "bus {bus}");
        // With nothing in it, it is the key as it comes.
        let mut s = strip(bus)?;
        put(chain(&mut s, bus), through(vec![]));
        assert!(render(&s)? == plain, "bus {bus}");
        // The second one and those that are off count for nothing.
        let mut s = strip(bus)?;
        let off = Module { on: false, ..through(vec![]) };
        for m in [off, through(vec![quieter()]), through(vec![])] {
            put(chain(&mut s, bus), m);
        }
        assert!(render(&s)? == sent, "bus {bus}");
    }
    Ok(())
}

/// Without a key, or within a container, it does nothing at all.
#[test]
fn elsewhere_the_device_changes_no_bit() -> Result<()> {
    for bus in [false, true] {
        let plain = render(&strip(bus)?)?;
        let mut s = strip(bus)?;
        let mut group = Module::new(Kind::Layers);
        group.chains[0] = vec![Module::layer(vec![through(vec![quieter()])])];
        let mut without = s.clone();
        put(chain(&mut s, bus), group.clone());
        group.chains[0][0].chains[0].clear();
        put(chain(&mut without, bus), group);
        assert!(render(&s)? == render(&without)?, "bus {bus}");
        let mut s = strip(bus)?;
        match bus {
            true => s.routing.buses[0].dynamics.key = Key::None,
            false => s.tracks[0].lane.routing.dynamics.key = Key::None,
        }
        let none = render(&s)?;
        assert!(none != plain);
        put(chain(&mut s, bus), through(vec![quieter()]));
        assert!(render(&s)? == none, "bus {bus}");
    }
    Ok(())
}

/// A latent device behind it moves nothing. One inside makes the key late by
/// what it needs, or the whole channel waits for it, and the mix with that.
#[test]
fn the_key_of_a_strip_is_in_step() -> Result<()> {
    let begins = |out: &[[f32; 2]]| {
        let fell = |i: &usize| out[*i][0] < 0.3;
        (3_000..out.len()).find(fell).unwrap()
    };
    for bus in [false, true] {
        let at = begins(&render(&strip(bus)?)?);
        assert!(at.abs_diff(4_000) < 12, "{at}");
        let mut s = strip(bus)?;
        put(chain(&mut s, bus), through(vec![]));
        put(chain(&mut s, bus), late().modules[0].clone());
        let behind = begins(&render(&s)?);
        assert!(behind.abs_diff(at) < 4, "bus {bus}: {behind} {at}");
        let wait = late().latency();
        let mut s = strip(bus)?;
        let mut m = through(vec![late().modules[0].clone()]);
        put(chain(&mut s, bus), m.clone());
        let inside = begins(&render(&s)?);
        assert!(inside.abs_diff(at + wait) < 4, "bus {bus}: {inside} {at} {wait}");
        let mut s = strip(bus)?;
        let line_up = m.kind.specs().iter().position(|s| s.name == "Line up");
        m.params[line_up.unwrap()] = 1.;
        put(chain(&mut s, bus), m);
        let lined = begins(&render(&s)?);
        assert!(lined.abs_diff(at) < 4, "bus {bus}: {lined} {at}");
    }
    Ok(())
}

/// "SC listen" plays the key of the strip in place of the channel, ahead of its
/// fader.
#[test]
fn the_key_of_a_strip_can_be_heard() -> Result<()> {
    for bus in [false, true] {
        let mut s = strip(bus)?;
        let mut m = through(vec![quieter()]);
        m.params[0] = 1.;
        put(chain(&mut s, bus), m);
        match bus {
            true => s.routing.buses[0].gain = 0.5,
            false => s.tracks[0].lane.volume = 0.5,
        }
        let out = render(&s)?;
        let want = 0.9 * 10f32.xpowf(-12. / 20.) * 0.5;
        assert!(out[1_000..3_990].iter().all(|f| f[0] == 0.), "bus {bus}");
        assert!((out[5_000][0] - want).abs() < 1e-3, "{bus} {:?}", out[5_000]);
        assert!((out[5_000][1] + want / 2.).abs() < 1e-3, "{:?}", out[5_000]);
    }
    Ok(())
}
