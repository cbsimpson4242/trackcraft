// SPDX-License-Identifier: GPL-3.0-or-later
//! What single layers send to buses.
use super::*;
use crate::audio::routing::{check, Output, Send};

fn send(bus: u16, level: f32, pre: bool) -> Send {
    Send { bus, level, pre }
}
/// One track with a container that is heard through a bus alone.
fn aside(kind: Kind, lanes: Vec<Lane>) -> Result<(Session, u16)> {
    let mut s = of(vec![with(keys(SOME, Voice::Sine)?, kind, lanes)]);
    let bus = s.routing.add("Hall")?;
    s.tracks[0].lane.routing.output = Output::Off;
    Ok((s, bus))
}
/// The same with everything on its usual way.
fn whole(s: &Session) -> Session {
    let mut s = s.clone();
    for t in &mut s.tracks {
        t.lane.routing.output = Output::Master;
        t.lane.lanes_mut(&mut |l| l.routing.sends.clear());
    }
    s
}

/// Behind its fader a layer sends just what is heard of it, whatever is in the
/// strips of the layers around it and of the track.
#[test]
fn a_layer_sends_what_is_heard_of_it() -> Result<()> {
    let mut lanes = vec![layer("A", Voice::Saw), layer("B", Voice::Square)];
    (lanes[0].volume, lanes[0].pan) = (0.6, -0.4);
    let (mut s, bus) = aside(Kind::Layers, lanes)?;
    (s.tracks[0].lane.volume, s.tracks[0].lane.pan) = (0.8, 0.3);
    rig(&mut s).params[0] = -4.;
    assert_eq!(loud(&mix(&s, 40_000)?), 0.);
    rig(&mut s).cells[0].lane.routing.sends = vec![send(bus, 0.5, false)];
    let got = mix(&s, 40_000)?;
    let mut alone = whole(&s);
    rig(&mut alone).cells[1].lane.mute = true;
    let want: Vec<f32> = mix(&alone, 40_000)?.iter().map(|x| x * 0.5).collect();
    assert!(loud(&want) > 0.02);
    close(&want, &got, 1e-6);
    // Ahead of the fader nothing turns it down, but a mute closes it.
    rig(&mut s).cells[0].lane.routing.sends = vec![send(bus, 0.5, true)];
    let got = mix(&s, 40_000)?;
    let mut bare = alone.clone();
    (bare.tracks[0].lane.volume, bare.tracks[0].lane.pan) = (1., 0.);
    rig(&mut bare).params[0] = 0.;
    let first = &mut rig(&mut bare).cells[0].lane;
    (first.volume, first.pan) = (1., 0.);
    let want: Vec<f32> = mix(&bare, 40_000)?.iter().map(|x| x * 0.5).collect();
    close(&want, &got, 1e-6);
    for pre in [false, true] {
        rig(&mut s).cells[0].lane.routing.sends[0].pre = pre;
        for shut in 0..4 {
            let mut s = s.clone();
            match shut {
                0 => rig(&mut s).cells[0].lane.mute = true,
                1 => rig(&mut s).cells[1].lane.solo = true,
                2 => s.tracks[0].lane.mute = true,
                _ => {
                    s.tracks.push(keys(SOME, Voice::Sine)?);
                    s.tracks[1].lane.routing.output = Output::Off;
                    s.tracks[1].lane.solo = true;
                }
            }
            assert_eq!(loud(&mix(&s, 20_000)?), 0., "{pre} {shut}");
        }
    }
    Ok(())
}
/// Devices behind the container do not make what goes past them early.
#[test]
fn what_layers_send_is_in_step_with_the_mix() -> Result<()> {
    let _dir = setup();
    let late = |l: &mut Lane| {
        l.sound.enabled = true;
        l.sound.insert(None, Module::host(studio("late")))
    };
    let mut inner = Rig::new(Kind::Layers);
    inner.cells.clear();
    inner.add(layer("Inside", Voice::Saw));
    let mut group = layer("Group", Voice::Sine);
    group.rig = Some(Box::new(inner));
    group.volume = 0.7;
    let (mut s, bus) = aside(Kind::Layers, vec![group, layer("Other", Voice::Sine)])?;
    let sends = &mut rig(&mut s).cells[0].lane.rig.as_mut().unwrap().cells[0];
    sends.lane.routing.sends = vec![send(bus, 1., false)];
    let mut want = whole(&s);
    rig(&mut want).cells[1].lane.mute = true;
    let want = mix(&want, 40_000)?;
    assert!(loud(&want) > 0.05);
    close(&want, &mix(&s, 40_000)?, 1e-6);
    // One behind the inner container, one behind the outer one, one beside.
    late(&mut rig(&mut s).cells[0].lane)?;
    close(&want, &mix(&s, 40_000)?, 1e-6);
    late(&mut s.tracks[0].lane)?;
    close(&want, &mix(&s, 40_000)?, 1e-6);
    late(&mut rig(&mut s).cells[1].lane)?;
    close(&want, &mix(&s, 40_000)?, 1e-6);
    Ok(())
}
/// A layer in the place of a pad has the strip of that pad as well.
#[test]
fn a_pad_sends_behind_its_own_strip() -> Result<()> {
    let mut t = keys(&[(36, 100), (37, 90), (36, 80)], Voice::Sine)?;
    let mut kit = instruments::factory(instruments::Kind::Drums).swap_remove(0);
    // Its level.
    kit.put(instruments::pad_place(0, 7), -15.);
    t.lane.sequence.as_mut().unwrap().play_with(kit.clone());
    let mut own = layer("Low", Voice::Saw);
    let one = kit.lone_pad(0).context("no pad")?;
    own.sequence.as_mut().unwrap().play_with(one);
    let mut s = of(vec![with(t, Kind::Pads, vec![])]);
    let bus = s.routing.add("Hall")?;
    rig(&mut s).add(own);
    rig(&mut s).cells[0].pad = Some(0);
    s.tracks[0].lane.routing.output = Output::Off;
    rig(&mut s).cells[0].lane.routing.sends = vec![send(bus, 1., false)];
    let got = mix(&s, 30_000)?;
    // The other pads are heard on the usual way alone.
    let mut want = whole(&s);
    let q = want.tracks[0].lane.sequence.as_mut().unwrap();
    q.notes.retain(|n| n.key == 36);
    let want = mix(&want, 30_000)?;
    assert!(loud(&want) > 1e-3, "{}", loud(&want));
    close(&want, &got, 1e-6);
    Ok(())
}

/// Moves what comes to the container as one, which sends know nothing of.
fn envelope(p: &Param) -> bool {
    matches!(
        p.inmost(),
        Param::Gain | Param::Pan | Param::Tremolo | Param::AutoPan | Param::Room
    )
}
/// Every chain without one inside sends all of itself.
fn leaves(l: &mut Lane, bus: u16) {
    for c in l.rig.iter_mut().flat_map(|r| &mut r.cells) {
        match c.lane.rig.as_ref().is_some_and(|r| !r.kind.beside()) {
            true => leaves(&mut c.lane, bus),
            false => c.lane.routing.sends = vec![send(bus, 1., false)],
        }
    }
}
/// A song of containers in containers, heard through a bus and through sends.
fn both(seed: u64) -> Result<Option<[Session; 2]>> {
    let mut s = nested(seed, false)?;
    s.tracks
        .retain(|t| t.lane.rig.as_ref().is_some_and(|r| !r.kind.beside()));
    if s.tracks.is_empty() {
        return Ok(None);
    }
    let bus = s.routing.add("Hall")?;
    for t in &mut s.tracks {
        t.lane.curves.retain(|c| !envelope(c.param.base()));
        t.lane.lanes_mut(&mut |l| {
            if l.rig.as_ref().is_some_and(|r| !r.kind.beside()) {
                l.sound = Default::default();
            }
            for m in &mut l.modulation.list {
                m.routes.retain(|r| !envelope(&r.to));
            }
        });
        t.lane.routing.output = Output::Bus(bus);
    }
    let mut other = s.clone();
    for t in &mut other.tracks {
        t.lane.routing.output = Output::Off;
        leaves(&mut t.lane, bus);
        ensure!(t.lane.rig.as_ref().unwrap().valid(), "invalid");
    }
    Ok(Some([s, other]))
}
#[test]
fn sends_of_all_layers_are_the_track() -> Result<()> {
    let mut heard = 0;
    for seed in 0..14 {
        let Some([a, b]) = both(seed)? else { continue };
        let (a, b) = (mix(&a, 24_000)?, mix(&b, 24_000)?);
        close(&a, &b, 2e-5 * loud(&a).max(1.));
        heard += usize::from(loud(&a) > 1e-3);
    }
    assert!(heard > 5, "{heard}");
    Ok(())
}

/// A device cannot listen to a bus that hears a layer of its own track, and the
/// list of sources says so beforehand.
#[test]
fn a_key_from_the_bus_of_an_own_layer_is_a_ring() -> Result<()> {
    use crate::audio::{plugins::Tap, routing::{ring::closing, Key}};
    let (mut s, bus) = aside(Kind::Layers, vec![layer("A", Voice::Saw)])?;
    let mut press = Module::new(sound::Kind::CompPlus);
    let (at, on) = press.kind.key_setting().unwrap();
    press.params[at] = on;
    press.tap = Some(Tap { key: Key::Bus(bus), pre: false, first: false });
    let sound = &mut s.tracks[0].lane.sound;
    sound.enabled = true;
    sound.insert(None, press)?;
    check(&s)?;
    assert_eq!(closing(&s, 0), [true, false]);
    rig(&mut s).cells[0].lane.routing.sends = vec![send(bus, 0.5, false)];
    let said = check(&s).unwrap_err().to_string();
    assert!(said.contains("feed back into itself"), "{said}");
    s.tracks[0].lane.sound.modules[0].tap = None;
    check(&s)?;
    assert_eq!(closing(&s, 0), [true, true]);
    Ok(())
}

/// Sends of every kind from anywhere, some of them moved.
fn sending(seed: u64) -> Result<Session> {
    let mut s = nested(seed, seed.is_multiple_of(2))?;
    let mut d = (seed + 77).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut dice = move |n: usize| {
        d ^= d << 13;
        d ^= d >> 7;
        d ^= d << 17;
        (d >> 16) as usize % n
    };
    let buses = [s.routing.add("Hall")?, s.routing.add("Room")?];
    let mut echo = Module::new(sound::Kind::Echo);
    echo.params[0] = echo.params[0].max(0.);
    s.routing.buses[0].effects.enabled = true;
    s.routing.buses[0].effects.insert(None, echo)?;
    s.routing.buses[1].sends = vec![send(buses[0], 0.5, false)];
    for i in 0..s.tracks.len() {
        let l = &mut s.tracks[i].lane;
        l.routing.sends = vec![send(buses[dice(2)], 0.3, dice(2) == 0)];
        l.lanes_mut(&mut |l| {
            for c in l.rig.iter_mut().flat_map(|r| &mut r.cells) {
                for bus in buses {
                    if dice(2) == 0 {
                        continue;
                    }
                    let level = dice(8) as f32 / 4.;
                    c.lane.routing.sends.push(send(bus, level, dice(3) == 0));
                }
            }
        });
        let owner = Owner::Track(i);
        let mut all = automation::list(&s, owner);
        all.retain(|p| matches!((p, p.inmost()), (Param::Within { .. }, Param::Send(_))));
        if all.is_empty() {
            continue;
        }
        let param = all[dice(all.len())].clone();
        let points = (0..4).map(|k| Point::new(k * 6_001, dice(100) as f32 / 100., Shape::Linear));
        automation::store(&mut s, owner, &param, points.collect())?;
        let of = modulation::all_mut(&mut s, owner).unwrap();
        let id = of.add(modulation::Modulator::new(
            modulation::Kind::Lfo,
            Home::Track,
        ))?;
        let to = &all[dice(all.len())];
        modulation::assign(&mut s, owner, id, 0, to, 0.4)?;
    }
    check(&s)?;
    Ok(s)
}
fn same(seeds: std::ops::Range<u64>) -> Result<()> {
    let _dir = setup();
    let mut heard = 0;
    for seed in seeds {
        let s = sending(seed)?;
        let by = |threads: usize| -> Result<Vec<u32>> {
            let mut g = Graph::new(&s, 0, false)?;
            g.pool = Pool::offline(threads);
            Ok(run(&mut g, 30_000)?.iter().map(|x| x.to_bits()).collect())
        };
        let one = by(1)?;
        // They are heard at all.
        let dry: Vec<u32> = {
            let mut s = s.clone();
            for t in &mut s.tracks {
                let own = t.lane.routing.sends.clone();
                t.lane.lanes_mut(&mut |l| l.routing.sends.clear());
                t.lane.routing.sends = own;
            }
            mix(&s, 30_000)?.iter().map(|x| x.to_bits()).collect()
        };
        heard += usize::from(one != dry);
        for threads in [2, 3, 4, 8] {
            assert!(one == by(threads)?, "seed {seed}, {threads} threads");
        }
        let file = render(&s)?;
        let n = file.len().min(one.len());
        let far = (0..n).find(|&i| f32::to_bits(file[i]) != one[i]);
        assert_eq!(far, None, "seed {seed} in an export");
    }
    assert!(heard > 0);
    Ok(())
}
#[test]
fn layers_that_send_are_the_same_on_any_number_of_threads() -> Result<()> {
    same(0..3)
}
#[test]
fn layers_that_send_are_the_same_on_any_number_of_threads_again() -> Result<()> {
    same(3..6)
}

#[test]
fn a_layer_cannot_feed_itself() -> Result<()> {
    let (mut s, bus) = aside(Kind::Layers, vec![layer("A", Voice::Saw)])?;
    let echo = s.routing.add("Echo")?;
    rig(&mut s).cells[0].lane.routing.sends = vec![send(bus, 1., false)];
    s.routing.buses[0].sends = vec![send(echo, 1., false)];
    check(&s)?;
    // The first bus hears the track that is fed by nothing but notes.
    s.routing.buses[1].sends = vec![send(bus, 1., false)];
    assert!(check(&s).is_err());
    s.routing.buses[1].sends.clear();
    // With the bus go the sends to it and what moves them.
    let owner = Owner::Track(0);
    let param = Param::Send(bus).under(session::rig::Way::new(&[1]));
    let points = vec![Point::new(0, 0.5, Shape::Linear)];
    automation::store(&mut s, owner, &param, points)?;
    crate::audio::routing::remove_bus(&mut s, bus)?;
    assert!(rig(&mut s).cells[0].lane.routing.sends.is_empty());
    assert!(automation::info(&s, owner, &param).is_none());
    mix(&s, 5_000)?;
    Ok(())
}
#[test]
fn nothing_is_allocated_while_layers_send() -> Result<()> {
    let (mut s, bus) = aside(
        Kind::Layers,
        vec![layer("A", Voice::Saw), layer("B", Voice::Sine)],
    )?;
    s.tracks[0].lane.routing.output = Output::Master;
    for (k, c) in rig(&mut s).cells.iter_mut().enumerate() {
        c.lane.routing.sends = vec![send(bus, 0.5, k == 1)];
    }
    let mut g = Graph::new(&s, 0, true)?;
    let mut out = [[0.; 2]; BLOCK];
    let owner = Owner::Track(0);
    let param = Param::Send(bus).under(session::rig::Way::new(&[1]));
    g.block(&mut out)?;
    let mut before = 0f32;
    for i in 0..60 {
        let x = i as f32 / 60.;
        let taken = allocations(|| {
            g.tweak(owner, &param, x);
            g.block(&mut out).unwrap();
        });
        assert_eq!(taken, 0, "block {i}");
        before = before.max(loud(out.as_flattened()));
    }
    assert!(before > 0.01);
    Ok(())
}

/// A track with a layer that sends to the second of two buses, by curve and
/// modulator as well.
fn sender() -> Result<(Session, u16)> {
    let (mut s, _) = aside(Kind::Layers, vec![layer("A", Voice::Saw), layer("B", Voice::Sine)])?;
    s.tracks[0].lane.routing.output = Output::Master;
    let echo = s.routing.add("Echo")?;
    rig(&mut s).cells[0].lane.routing.sends = vec![send(echo, 0.7, true)];
    let param = Param::Send(echo).under(session::rig::Way::new(&[1]));
    let owner = Owner::Track(0);
    let points = [(0, 0.1), (20_000, 0.9)].map(|p| Point::new(p.0, p.1, Shape::Linear));
    automation::store(&mut s, owner, &param, points.into())?;
    let lfo = modulation::Modulator::new(modulation::Kind::Lfo, Home::Track);
    let of = modulation::all_mut(&mut s, owner).context("no modulators")?;
    let id = of.add(lfo)?;
    modulation::assign(&mut s, owner, id, 0, &param, 0.3)?;
    check(&s)?;
    Ok((s, echo))
}
/// Every place that names the bus of a layer's send.
fn named(s: &Session, track: usize) -> (Vec<u16>, Vec<u16>) {
    let l = &s.tracks[track].lane;
    let sends = l.layers().into_iter().flat_map(|l| &l.routing.sends);
    let curves = l.curves.iter().filter_map(|c| c.param.sends_to());
    (sends.map(|x| x.bus).collect(), curves.chain(l.modulation.sends()).collect())
}
#[test]
fn sends_of_layers_find_their_bus_in_another_project() -> Result<()> {
    let (s, _) = sender()?;
    let lifted = s.lift_tracks(&[0], &[])?;
    let to = session::folders::Place {
        folder: 0,
        index: 1,
    };
    // Under another number there, and with another one before it.
    let mut new = of(vec![keys(SOME, Voice::Sine)?]);
    for name in ["One", "Two", "Three"] {
        new.routing.add(name)?;
    }
    let echo = new.routing.add("Echo")?;
    let (at, lost) = new.drop_tracks(&lifted, to, false)?;
    assert_eq!((at, lost), (1, vec![]));
    assert_eq!(named(&new, 1), (vec![echo], vec![echo; 2]));
    new.check_whole()?;
    // Where there is none of that name nothing is left of it.
    let mut new = of(vec![keys(SOME, Voice::Sine)?]);
    let (at, lost) = new.drop_tracks(&lifted, to, false)?;
    assert_eq!((at, lost), (1, vec!["the send to Echo".to_string()]));
    assert_eq!(named(&new, 1), (vec![], vec![]));
    new.check_whole()?;
    mix(&new, 5_000)?;
    Ok(())
}
#[test]
fn a_preset_of_layers_sends_to_the_bus_of_that_name() -> Result<()> {
    use session::preset::{Put, Which};
    let (s, _) = sender()?;
    let rack = s.rack(Owner::Track(0), Which::Voice)?;
    let mut new = of(vec![keys(SOME, Voice::Sine)?]);
    new.routing.add("One")?;
    new.routing.add("Two")?;
    let echo = new.routing.add("Echo")?;
    let put = Put::Instead {
        old: Which::Voice,
        keep: false,
    };
    new.put_rack(Owner::Track(0), &rack, put)?;
    assert_eq!(named(&new, 0).0, [echo]);
    new.check_whole()?;
    let mut bare = of(vec![keys(SOME, Voice::Sine)?]);
    let done = bare.put_rack(Owner::Track(0), &rack, put)?;
    assert!(!done.lost.is_empty() && named(&bare, 0) == (vec![], vec![]));
    bare.check_whole()?;
    Ok(())
}
/// What takes the layers of an instrument apart would lose what they send.
#[test]
fn sends_of_layers_are_not_lost_silently() -> Result<()> {
    use session::bounce::{Order, Point as At, Spot, Tail, What};
    let (mut s, echo) = sender()?;
    let order = Order {
        what: What::Spots(vec![Spot::Track(0)], None),
        point: At::Strip,
        tail: Tail::Silent,
        returns: false,
    };
    let why = s.moves_along(&order).unwrap_err().to_string();
    assert!(why.contains("sends of their own"), "{why}");
    // One layer alone comes out of its container, but not with a send.
    rig(&mut s).cells.truncate(1);
    let why = s.clone().tracks[0].disclose().unwrap_err().to_string();
    assert!(why.contains("sends of its own"), "{why}");
    crate::audio::routing::remove_bus(&mut s, echo)?;
    s.moves_along(&order)?;
    s.tracks[0].disclose()?;
    s.check_whole()?;
    Ok(())
}
/// A bus is a member of a stem type if the layers of a track of that type send
/// there, just as it is with a send of the track.
#[test]
fn a_bus_that_layers_feed_belongs_to_their_stem_type() -> Result<()> {
    let (mut s, echo) = sender()?;
    s.tracks[0].lane.stem = session::stemtypes::Type::parse("Bass")?;
    let bass = s.tracks[0].lane.stem.clone().context("no type")?;
    let of = |s: &Session| s.members(&s.types(), &bass).buses;
    rig(&mut s).cells[0].lane.routing.sends[0].pre = false;
    let by_layer = of(&s);
    let own = std::mem::take(&mut rig(&mut s).cells[0].lane.routing.sends);
    assert!(!of(&s).contains(&echo) || by_layer.contains(&echo));
    s.tracks[0].lane.routing.sends = own;
    assert_eq!(by_layer, of(&s));
    Ok(())
}
/// A file of a project without them has no word about them.
#[test]
fn layers_without_sends_are_saved_as_they_were() -> Result<()> {
    let (mut s, bus) = sender()?;
    let text = |s: &Session| -> Result<String> {
        Ok(serde_json::to_string(&s.tracks[0].lane.rig)?)
    };
    assert!(text(&s)?.contains("sends"));
    crate::audio::routing::remove_bus(&mut s, bus)?;
    let plain = text(&s)?;
    assert!(!plain.contains("sends") && !plain.contains("routing"), "{plain}");
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.tcs");
    let (s, _) = sender()?;
    s.save(&path, false)?;
    let back = Session::open(&path)?;
    assert!(back.tracks[0].lane == s.tracks[0].lane);
    Ok(())
}
