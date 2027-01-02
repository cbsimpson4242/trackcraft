// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins, receivers and keys in the loop of a reverb, in a whole mix. The
//! same for the delays is in `round_tests.rs`.
use super::{
    latency_tests::bend,
    live_tests::{hear, left},
    round_tests::{late, short, sound},
    tests::setup,
    *,
};
use crate::{
    audio::{
        graph_tests::assert_same,
        routing::{self, Key, Output as Way},
        sound::{Kind, Module},
        tests::render,
        Graph, Playback, RATE,
    },
    session::Session,
};

const ROOMS: [Kind; 2] = [Kind::Reverb, Kind::ReverbPlus];

fn room(kind: Kind, back: Vec<Module>) -> Module {
    let mut m = Module::new(kind);
    for (v, s) in m.params.iter_mut().zip(kind.specs()) {
        match s.name {
            "Mix" => *v = 1.,
            // All lines at rest and long, and nothing that changes over time.
            "Mod depth" | "Early" => *v = 0.,
            "Size" | "Decay" => *v = s.default * 1.5,
            _ => {}
        }
    }
    m.chains = vec![vec![], back];
    m
}
fn two_way() -> Module {
    let mut slow = Module::new(Kind::TwoWay);
    let phase = slow.kind.specs().iter().position(|s| s.name == "Phase");
    slow.params[phase.unwrap()] = 1.;
    slow
}

/// A plug-in that only takes time is given what goes round sooner. As long as the
/// shortest line has room for that, not a sample is another one.
#[test]
fn a_late_plugin_in_the_loop_of_a_reverb_is_on_time() -> Result<()> {
    let _dir = setup();
    for kind in ROOMS {
        let mut s = short(1, 90_000)?;
        // Below the limiter of the loop.
        let with = |back: Vec<Module>| {
            let mut all = sound(vec![Module::new(Kind::Gain), room(kind, back)]);
            all.modules[0].params[0] = -30.;
            all
        };
        s.tracks[0].lane.sound = with(vec![]);
        let plain = render(&s)?;
        for frames in [0., 100., 800.] {
            s.tracks[0].lane.sound = with(vec![late(frames)]);
            s.settle_plugins();
            let m = &s.tracks[0].lane.sound.modules[1];
            assert_eq!(m.latency(), 0, "{kind:?}");
            let [_, more] = m.round(s.rate).unwrap();
            assert_eq!(more, 0., "{kind:?} {frames}");
            let y = render(&s)?;
            let off = y.iter().zip(&plain).map(|(a, b)| (a - b).abs());
            let off = off.fold(0., f32::max);
            assert!(off < 1e-6, "{kind:?} {frames} {off}");
            assert!(y[100_000..].iter().any(|x| x.abs() > 1e-5), "{kind:?}");
        }
        // More than a line has is said. The room is larger, so its tail lasts
        // longer, and dies down all the same.
        s.tracks[0].lane.sound = with(vec![late(6000.)]);
        s.settle_plugins();
        let m = &s.tracks[0].lane.sound.modules[1];
        let [_, more] = m.round(s.rate).unwrap();
        assert!(more > 50. && more < 125., "{kind:?} {more}");
        let y = render(&s)?;
        let level = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
        let share = level(&y[80_000..]) / level(&plain[80_000..]);
        assert!((0.7..20.).contains(&share), "{kind:?} {share}");
        assert!(level(&y[150_000..]) < 0.5 * level(&y[80_000..110_000]), "{kind:?}");
    }
    Ok(())
}

/// What listens to other tracks in there, hosted or not, also within another
/// container behind something slow.
fn full() -> Result<Session> {
    let mut s = short(4, 60_000)?;
    let one = routing::track_key(&mut s, 1)?;
    let bus = s.routing.add("Room")?;
    let mut receiver = Module::new(Kind::Receiver);
    receiver.tap = Tap::at(one);
    let mut press = Module::new(Kind::CompPlus);
    let (at, on) = press.kind.key_setting().unwrap();
    press.params[at] = on;
    press.tap = Tap::at(one);
    let mut inner = room(Kind::Reverb, vec![late(50.)]);
    inner.params[0] = 0.5;
    s.tracks[0].lane.sound = sound(vec![
        two_way(),
        room(Kind::ReverbPlus, vec![receiver, late(100.)]),
    ]);
    let mut both = room(Kind::Reverb, vec![press, two_way()]);
    both.chains[0] = vec![late(30.)];
    s.tracks[2].lane.sound = sound(vec![both]);
    s.tracks[3].lane.routing.output = Way::Bus(bus);
    let b = s.routing.buses.iter_mut().find(|b| b.id == bus).unwrap();
    b.effects = sound(vec![room(Kind::ReverbPlus, vec![inner])]);
    s.settle_plugins();
    Ok(s)
}
#[test]
fn rooms_with_devices_sound_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let s = full()?;
    for seed in 0..2 {
        assert!(assert_same(&s, seed, 40_000, 1)?);
    }
    // What plays is what an export writes.
    let still = left(&render(&s)?);
    let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let live = hear(&mut out, 100);
    let still: Vec<_> = still.into_iter().map(|x| x.clamp(-1., 1.)).collect();
    let n = live.len().min(still.len());
    assert!(live[..n] == still[..n]);
    Ok(())
}

/// A key or a receiver in a loop waits for its source like any other, and a
/// source that hears this track in turn is refused.
#[test]
fn sources_in_a_room_follow_the_rules_for_rings() -> Result<()> {
    let _dir = setup();
    let mut s = full()?;
    routing::check(&s)?;
    let id = s.tracks[0].lane.sound.modules[1].chains[1][0].id;
    let all = s.listeners();
    let here = all.iter().filter(|l| format!("{:?}", l.who).contains(&format!("{id})")));
    assert!(here.count() > 0, "{all:?}");
    let own = routing::track_key(&mut s, 0)?;
    assert!(matches!(own, Key::Track(_)));
    s.tracks[0].lane.sound.modules[1].chains[1][0].tap = Tap::at(own);
    let e = routing::check(&s).unwrap_err().to_string();
    assert!(e.contains("feed back into itself"), "{e}");
    assert!(Graph::new(&s, 0, false).is_err());
    Ok(())
}

/// The mix is made again while nothing but the tail can be heard. It goes on to
/// the bit where nothing of the reverb has changed, and without a click where
/// its loop got another device, its first one, or lost the last.
#[test]
fn a_tail_goes_on_in_a_new_graph() -> Result<()> {
    let _dir = setup();
    let filter = || Module::new(Kind::Lowpass);
    for kind in ROOMS {
        let with = |back: Vec<Module>, more: bool| -> Result<Session> {
            let mut s = short(2, 200_000)?;
            s.tracks[1].lane.mute = true;
            s.tracks[0].lane.sound = sound(vec![room(kind, back)]);
            if more {
                s.tracks[1].lane.sound = sound(vec![Module::new(Kind::Gain)]);
            }
            s.settle_plugins();
            Ok(s)
        };
        let play = |a: &Session, b: Option<&Session>| -> Result<Vec<f32>> {
            let (play, mut out) = Playback::simulated(a, 0, false, RATE)?;
            let mut all = hear(&mut out, 40);
            if let Some(b) = b {
                assert!(play.replace_graph(b, false)?);
                out.settle();
            }
            all.extend(hear(&mut out, 60));
            Ok(all)
        };
        for (what, back) in [("a filter", vec![filter()]), ("a plug-in", vec![late(100.)])] {
            let (a, b) = (with(back.clone(), false)?, with(back, true)?);
            let (want, got) = (play(&a, None)?, play(&a, Some(&b))?);
            assert!(want[45 * 512..].iter().any(|x| x.abs() > 1e-4));
            let first = want.iter().zip(&got).position(|(a, b)| a != b);
            assert_eq!(first, None, "{kind:?} with {what}");
        }
        for (what, before, after) in [
            ("its first", vec![], vec![filter()]),
            ("a plug-in", vec![], vec![late(500.)]),
            ("another", vec![filter()], vec![filter(), two_way()]),
            ("none", vec![filter()], vec![]),
        ] {
            let (a, b) = (with(before, false)?, with(after, false)?);
            let (want, got) = (play(&a, None)?, play(&a, Some(&b))?);
            let here = 38 * 512..46 * 512;
            let (sharp, _) = bend(&got[here.clone()]);
            let (usual, _) = bend(&want[here.clone()]);
            assert!(sharp <= usual * 1.2, "{kind:?} gets {what}: {sharp} {usual}");
            let level = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
            let (x, y) = (level(&got[here.clone()]), level(&want[here]));
            assert!((0.5..2.).contains(&(x / y)), "{kind:?} gets {what}: {x} {y}");
        }
    }
    Ok(())
}
