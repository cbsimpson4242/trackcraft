// SPDX-License-Identifier: GPL-3.0-or-later
//! Hardware in the chains of containers, and receivers of tracks that play to
//! outputs of their own.
use super::*;
use crate::audio::plugins::Tap;
use crate::session::{
    rig::{Kind as Sort, Rig as Holder},
    Lane, Note, Sequence, Voice,
};
use routing::Key;
use sound::{nest::Spot as Berth, Kind};

fn hum(n: u32) -> f32 {
    noise(n as usize) / 3. + (n as f32 * 0.021).sin() / 4.
}
/// Something with chains, and hardware in one of them.
fn holder(kind: Kind, hard: Option<(usize, &Module)>) -> sound::Patch {
    let mut m = Module::new(kind);
    m.id = 1;
    if kind.layered() {
        m.chains[0] = vec![Module::layer(vec![]), Module::layer(vec![])];
    }
    let (count, layered) = (m.chain_names().len(), kind.layered());
    if let Some((n, hard)) = hard {
        match layered {
            true => m.chains[0][n % 2].chains[0].push(hard.clone()),
            false => m.room(n % count).unwrap().push(hard.clone()),
        }
    }
    let mut p = sound::Patch {
        enabled: true,
        ..Default::default()
    };
    p.insert(None, m).unwrap();
    assert!(p.valid(), "{kind:?}");
    p
}
fn near(a: &[Frame], b: &[Frame], what: &str) {
    let far = |(a, b): (&Frame, &Frame)| (0..2).any(|c| (a[c] - b[c]).abs() > 2e-6);
    assert_eq!(a.iter().zip(b).position(far), None, "{what}");
}
const SPLITS: [Kind; 6] = [
    Kind::TwoWay,
    Kind::MidSide,
    Kind::LeftRight,
    Kind::Chain,
    Kind::Layers,
    Kind::Corners,
];

#[test]
fn bands_and_layers_stay_in_step_with_hardware_in_one_of_them() -> Result<()> {
    let mut t = track("Band", 30_000, hum);
    let wire = effect(Pair(2), Pair(2), 900).modules.remove(0);
    for kind in SPLITS {
        t.lane.sound = holder(kind, None);
        let want = mix(&song(vec![t.clone()]))?;
        assert!(want.iter().any(|f| f[0].abs() > 0.1), "{kind:?}");
        for n in 0..2 {
            // It gives back what it is sent, a cable later.
            t.lane.sound = holder(kind, Some((n, &wire)));
            let d = taped(4, 4, 256);
            d.bench().cable = Some(900);
            let rig = d.rig();
            let p = play(&rig, &song(vec![t.clone()]))?;
            d.run(60_000);
            let from = zero(&p);
            let heard = pair(&d, 0);
            let what = format!("{kind:?} {n}");
            near(&heard[from..from + 30_000], &want, &what);
            assert!(!quiet(&pair(&d, 2)), "{what}: nothing was sent");
            assert_eq!(d.bench().allocated, 0);
            drop(p);
            // Without any mix of it, it only takes its time.
            let mut dry = wire.clone();
            set(&mut dry, "Mix", 0.);
            t.lane.sound = holder(kind, Some((n, &dry)));
            near(&mix(&song(vec![t.clone()]))?, &want, &what);
        }
    }
    Ok(())
}
/// A repeat that goes out to hardware and back again is on its frame, however
/// long the cable, as long as the delay is longer than that and the head start of
/// the mix. A shorter one is held at what these two take.
#[test]
fn hardware_in_the_loop_of_a_delay_keeps_the_repeats_on_their_frames() -> Result<()> {
    let beats = |n: u32| if n < 5000 { hum(n) / 2. } else { 0. };
    let mut t = track("Echoes", 60_000, beats);
    let wire = effect(Pair(2), Pair(2), 900).modules.remove(0);
    let loops = |k: &Kind| sound::rounds::loops(*k);
    for kind in Kind::ALL.into_iter().filter(loops) {
        let delay = |inside: &Module, ms: f32| {
            let mut p = holder(kind, Some((0, inside)));
            for (v, s) in p.modules[0].params.iter_mut().zip(kind.specs()) {
                match s.name {
                    "Sync" => *v = 0.,
                    _ if s.unit == sound::Unit::Ms => *v = ms,
                    _ => {}
                }
            }
            p
        };
        // The mix is that far ahead of the speakers, and works in blocks.
        let least = (bay::latency(900, Rate::FILE) + BLOCK + 4) as f64 / 48.;
        let short = delay(&wire, 170.).modules[0].too_short(120., Rate::FILE);
        assert!((short.unwrap() - least).abs() < 0.1, "{kind:?} {short:?} {least}");
        t.lane.sound = delay(&Module::new(Kind::Gain), 250.);
        let want = mix(&song(vec![t.clone()]))?;
        assert!(want[36_000..].iter().any(|f| f[0].abs() > 1e-3), "{kind:?}");
        t.lane.sound = delay(&wire, 250.);
        let d = taped(4, 4, 256);
        d.bench().cable = Some(900);
        let rig = d.rig();
        let p = play(&rig, &song(vec![t.clone()]))?;
        d.run(90_000);
        let from = zero(&p);
        let heard = pair(&d, 0);
        near(&heard[from..from + 60_000], &want, &format!("{kind:?}"));
        assert!(!quiet(&pair(&d, 2)), "{kind:?}: nothing was sent");
        assert_eq!(d.bench().allocated, 0);
    }
    Ok(())
}
/// No line of a reverb is as long as the way out to hardware and back again. So
/// its rounds take longer, which the device says, and what comes back is the same
/// whatever the blocks of the sound card are.
#[test]
fn hardware_in_the_loop_of_a_reverb_makes_its_rounds_longer() -> Result<()> {
    let beats = |n: u32| if n < 5000 { hum(n) / 8. } else { 0. };
    let mut t = track("Hall", 90_000, beats);
    let wire = effect(Pair(2), Pair(2), 900).modules.remove(0);
    for kind in [Kind::Reverb, Kind::ReverbPlus] {
        let place = sound::rounds::place(kind).unwrap();
        t.lane.sound = holder(kind, Some((place, &wire)));
        let [all, more] = t.lane.sound.modules[0].round(Rate::FILE).unwrap();
        let wire = bay::latency(900, Rate::FILE) as f64 / 48.;
        assert!(more > wire / 2. && more < wire + 10., "{kind:?} {more} {wire}");
        assert!(all > more, "{kind:?} {all} {more}");
        let mut before: Option<Vec<Frame>> = None;
        for block in [256, 64] {
            let d = taped(4, 4, block);
            d.bench().cable = Some(900);
            let rig = d.rig();
            let p = play(&rig, &song(vec![t.clone()]))?;
            d.run(120_000);
            let from = zero(&p);
            let heard = pair(&d, 0)[from..from + 90_000].to_vec();
            assert!(!quiet(&pair(&d, 2)), "{kind:?}: nothing was sent");
            assert_eq!(d.bench().allocated, 0);
            // It rings on behind the music, and dies down.
            let level = |x: &[Frame]| x.iter().map(|f| f[0] * f[0]).sum::<f32>();
            let (early, late) = (level(&heard[10_000..40_000]), level(&heard[60_000..]));
            assert!(late > 0. && late < early / 2., "{kind:?} {early} {late}");
            if let Some(b) = &before {
                near(&heard, b, &format!("{kind:?}"));
            }
            before = Some(heard);
        }
    }
    Ok(())
}
#[test]
fn hardware_goes_into_every_chain() {
    for hard in [Kind::HardwareFx, Kind::HardwareSynth] {
        for kind in Kind::ALL.into_iter().filter(|k| Module::new(*k).contains()) {
            if kind == Kind::Layer {
                continue;
            }
            let empty = holder(kind, None);
            let id = empty.modules[0].id;
            for (n, name) in empty.modules[0].chain_names().iter().enumerate() {
                let mut p = empty.clone();
                let to = match kind.layered() {
                    true => p.modules[0].chains[0][n % 2].id,
                    false => id,
                };
                let chain = if kind.layered() { 0 } else { n };
                let spot = Berth {
                    home: Some((to, chain)),
                    at: 0,
                };
                let done = p.put(spot, vec![Module::new(hard)]);
                // Neither by itself nor inside of something else.
                let mut around = Module::new(Kind::Chain);
                around.chains[0].push(Module::new(hard));
                let deep = p.put(spot, vec![around]);
                done.unwrap_or_else(|e| panic!("{kind:?} {name}: {e:#}"));
                deep.unwrap_or_else(|e| panic!("{kind:?} {name}: {e:#}"));
                assert!(p.valid());
            }
        }
    }
}

/// A track that plays these keys.
fn keys(voice: Voice) -> Result<Track> {
    let mut q = Sequence::new(120, 1);
    let one = |i: u32| Note {
        tick: i * 3 * session::STEP,
        key: 50 + i as u8 * 4,
        len: session::STEP * 2,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    q.notes = (0..4).map(one).collect();
    let mut t = session::sequence_track("Keys".into(), q, voice, 0, &[])?;
    t.lane.volume = 1.;
    Ok(t)
}
fn layered(sort: Sort, sound: sound::Patch) -> Result<Session> {
    let mut t = keys(Voice::Saw)?;
    let mut rig = Holder::new(sort);
    rig.cells.clear();
    let count = match sort {
        Sort::Chain => 1,
        Sort::Corners => 4,
        _ => 2,
    };
    for i in 0..count {
        let mut l = Lane::cell(format!("Layer {i}"));
        l.voice = [Voice::Saw, Voice::Sine][i % 2];
        rig.add(l);
    }
    rig.cells[0].lane.sound = sound;
    if sort == Sort::Pads {
        rig.cells[0].pad = Some(14);
        rig.cells[1].pad = Some(18);
        let patch = instruments::factory(instruments::Kind::Drums).swap_remove(0);
        t.lane.sequence.as_mut().unwrap().play_with(patch);
    }
    assert!(rig.valid());
    t.lane.rig = Some(Box::new(rig));
    Ok(song(vec![t]))
}
#[test]
fn a_layer_with_hardware_stays_in_step_with_the_others() -> Result<()> {
    for sort in Sort::ALL {
        let want = mix(&layered(sort, Default::default())?)?;
        let s = layered(sort, effect(Pair(2), Pair(2), 700))?;
        let d = taped(4, 4, 256);
        d.bench().cable = Some(700);
        let rig = d.rig();
        let p = play(&rig, &s)?;
        d.run(110_000);
        let from = zero(&p);
        let len = want.len().min(90_000);
        near(&pair(&d, 0)[from..from + len], &want[..len], sort.name());
        if sort != Sort::Replacer {
            // Nothing is loud enough on a track without sound of its own.
            assert!(!quiet(&pair(&d, 2)), "{sort:?}: nothing was sent");
        }
        assert_eq!(p.stats.underruns.load(Relaxed), 0);
        assert_eq!(d.bench().allocated, 0);
    }
    Ok(())
}
#[test]
fn hardware_instruments_in_layers_get_their_notes_in_time() -> Result<()> {
    let mut m = Module::new(Kind::HardwareSynth);
    m.id = 4;
    m.port = Some("some port".into());
    set(&mut m, "Return", Jack::code(Some(Mono(1))));
    set(&mut m, "Channel", 3.);
    set(&mut m, "Delay", 200.);
    let sound = sound::Patch {
        enabled: true,
        modules: vec![m],
        ..Default::default()
    };
    let mut s = layered(Sort::Layers, sound)?;
    let rig = s.tracks[0].lane.rig.as_mut().unwrap();
    // The other layer is silent, and this one leaves out the lowest key.
    rig.cells[1].on = false;
    rig.cells[0].bounds[0] = 52;
    let cell = rig.cells[0].id;
    let spots = bay::spots(&s);
    assert_eq!(spots.len(), 1);
    assert_eq!(spots[0].way.path(), [cell]);
    assert_eq!(spots[0].notes.as_ref().unwrap().channel, 2);
    let d = taped(2, 2, 256);
    let struck: Arc<std::sync::Mutex<Vec<u64>>> = Default::default();
    let known = struck.clone();
    d.bench().air = Some(Box::new(move |at, c| {
        let hit = c == 1 && known.lock().unwrap().iter().any(|n| n + 200 == at);
        f32::from(u8::from(hit)) / 2.
    }));
    let rig = d.rig();
    let p = play(&rig, &s)?;
    let clock = p.clock();
    let base = p.intro as i64;
    let mut played = vec![];
    for _ in 0..420 {
        d.wait(3_000);
        for pulse in clock.board.pulses() {
            assert_eq!((pulse.device, pulse.way.path()), (5, &[cell][..]));
            if let midiout::What::On { key, .. } = pulse.what {
                played.push(key);
                let at = base + pulse.frame;
                assert!(at >= d.at() as i64 + 1_000, "a note came too late");
                struck.lock().unwrap().push(at as u64);
            }
        }
        d.turn();
    }
    assert_eq!(played, [54, 58, 62]);
    let heard = &pair(&d, 0)[zero(&p)..];
    let hits: Vec<usize> = (0..90_000).filter(|n| heard[*n][0] != 0.).collect();
    let want: Vec<usize> = (1..4)
        .map(|i| i * 3 * session::STEP as usize * 50)
        .collect();
    assert_eq!(hits, want);
    Ok(())
}

#[test]
fn a_receiver_hears_a_track_that_plays_to_another_output() -> Result<()> {
    let mut far = track("Far", 40_000, hum);
    (far.lane.volume, far.lane.pan) = (0.7, 0.3);
    far.lane.routing.id = 1;
    let mut plain = far.clone();
    plain.lane.routing.output = Output::Master;
    let want = mix(&song(vec![plain.clone()]))?;
    (plain.lane.volume, plain.lane.pan) = (1., 0.);
    let raw = mix(&song(vec![plain]))?;
    for (output, pre) in [
        (Output::Port(Pair(2)), false),
        (Output::Port(Pair(2)), true),
        (Output::Off, false),
        // One that this device does not have plays with the master.
        (Output::Port(Pair(40)), false),
    ] {
        far.lane.routing.output = output;
        let mut ear = Module::new(Kind::Receiver);
        ear.tap = Some(Tap {
            key: Key::Track(1),
            pre,
            first: false,
        });
        ear.params[1] = 1.;
        // Inside of a layer of another track, to be sure.
        let mut near_by = track("Near", 40_000, |_| 0.);
        near_by.lane.routing.id = 2;
        near_by.lane.sound = holder(Kind::Layers, Some((0, &ear)));
        let s = song(vec![far.clone(), near_by]);
        let d = taped(4, 2, 256);
        let rig = d.rig();
        let p = play(&rig, &s)?;
        d.run(60_000);
        let from = zero(&p);
        let what = format!("{output:?} {pre}");
        let heard = pair(&d, 0)[from..from + 40_000].to_vec();
        let took = if pre { &raw } else { &want };
        if output == Output::Port(Pair(40)) {
            let twice: Vec<Frame> = want.iter().map(|f| [f[0] * 2., f[1] * 2.]).collect();
            near(&heard, &twice, &what);
        } else {
            near(&heard, took, &what);
        }
        let own = pair(&d, 2)[from..from + 40_000].to_vec();
        match output {
            Output::Port(Pair(2)) => near(&own, &want, &what),
            _ => assert!(quiet(&own), "{what}"),
        }
        assert_eq!(d.bench().allocated, 0);
    }
    Ok(())
}
