// SPDX-License-Identifier: GPL-3.0-or-later
//! Every edit while the song plays makes the mix again. Nobody hears that: each
//! device, insert and patch goes on with all that it holds, to the bit, on a
//! track, on a bus and inside of a container.
use super::{
    edited_tests::song,
    sound::{Kind, Module, Patch},
    turned_tests::{blocks, hand_over},
    reshape_tests::steepest,
    *,
};
use crate::session::{notefx, Device, Note, Rate};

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
    let chord = chord()?;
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

type Change = (&'static str, fn(&mut Patch));
fn add(p: &mut Patch, after: Option<usize>, kind: Kind) {
    p.insert(after, Module::new(kind)).unwrap();
}
/// An echo that comes soon enough to be heard here.
fn soon() -> Module {
    let mut m = Module::new(Kind::Echo);
    for (name, value) in [("Sync", 0.), ("Time", 30.)] {
        if let Some(i) = m.kind.specs().iter().position(|s| s.name == name) {
            m.params[i] = value;
        }
    }
    m
}
/// Of a sound with a saturator, a compressor and a room.
const DEVICES: [Change; 16] = [
    ("a gain in front", |p| add(p, None, Kind::Gain)),
    ("an echo in front", |p| {
        p.insert(None, soon()).unwrap();
    }),
    ("an echo behind", |p| {
        p.insert(Some(2), soon()).unwrap();
    }),
    ("another room", |p| add(p, Some(2), Kind::Reverb)),
    ("a chorus between", |p| add(p, Some(0), Kind::Chorus)),
    ("an equalizer", |p| add(p, Some(1), Kind::Eq)),
    ("one that is late", |p| add(p, Some(1), Kind::DeEsser)),
    ("a container", |p| add(p, Some(1), Kind::Chain)),
    ("into a container", |p| {
        add(p, Some(1), Kind::Chain);
        let m = p.remove(0).unwrap();
        p.nest(1, 0, m).unwrap();
    }),
    ("the first one off", |p| p.modules[0].on = false),
    ("the room off", |p| p.modules[2].on = false),
    ("the first one gone", |p| {
        p.remove(0);
    }),
    ("all of them gone", |p| p.modules.clear()),
    ("all of them off", |p| p.enabled = false),
    ("the other way round", |p| p.modules.reverse()),
    ("one for another", |p| {
        p.remove(0);
        add(p, None, Kind::Clipper);
    }),
];
/// Whatever is added, taken away, switched or moved is not heard as a click, nor
/// by an echo or a room that says it again later.
#[test]
fn devices_come_and_go_without_a_click() -> Result<()> {
    let sound = sounding(&[Kind::Saturator, Kind::Compressor, Kind::Reverb]);
    assert_eq!(sound.modules[2].kind, Kind::Reverb);
    let mut wrong = vec![];
    for on_bus in [false, true] {
        let mut s = song(Rate::FILE)?;
        s.tracks[1].lane.mute = true;
        if on_bus {
            let bus = s.routing.add("Group")?;
            s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
        }
        let place = |s: &mut Session, p: Patch| match on_bus {
            true => s.routing.buses[0].effects = p,
            false => s.tracks[0].lane.sound = p,
        };
        place(&mut s, sound.clone());
        let usual = steepest(&tests::excerpt(&s, AT, 20 * BLOCK)?);
        for (name, change) in DEVICES {
            let (mut next, mut p) = (s.clone(), sound.clone());
            change(&mut p);
            place(&mut next, p);
            let usual = usual.max(steepest(&tests::excerpt(&next, AT, 20 * BLOCK)?));
            let mut out = vec![];
            let mut graph = Graph::new(&s.at_own(), AT, false)?;
            blocks(&mut graph, 20, &mut out)?;
            for to in [&next, &s] {
                let seam = out.len();
                graph = hand_over(&mut graph, Graph::new(&to.at_own(), 0, false)?, &mut out)?;
                blocks(&mut graph, 20, &mut out)?;
                let step = steepest(&out[seam - 64..]) / usual;
                if step > 1.3 {
                    wrong.push(format!("{name}, on a bus: {on_bus}: {step:.2} times as steep"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

/// A track that hears another one waits for that as long as it is late. Where
/// that changes, what rings in the devices of the track goes on, and nobody hears
/// a click of what comes in at another moment.
#[test]
fn what_rings_goes_on_where_a_track_waits_otherwise_for_its_key() -> Result<()> {
    for kind in [Kind::Reverb, Kind::ReverbPlus, Kind::Echo] {
        for ends in [true, false] {
            let mut s = song(Rate::FILE)?;
            s.tracks.push(s.tracks[1].clone());
            s.tracks[2].lane.routing = Default::default();
            let keys = [routing::track_key(&mut s, 1)?, routing::track_key(&mut s, 2)?];
            (1..3).for_each(|i| s.tracks[i].lane.volume = 0.);
            let l = &mut s.tracks[0].lane;
            l.sound = sounding(&[kind, Kind::CompPlus]);
            if kind == Kind::Echo {
                let id = l.sound.modules[0].id;
                l.sound.modules[0] = Module { id, ..soon() };
            }
            l.routing.dynamics.key = keys[0];
            let (at, on) = Kind::CompPlus.key_setting().context("no key")?;
            l.sound.modules[1].params[at] = on;
            if ends {
                // Only its tail is there when the other one gets late.
                let c = &mut l.clips[0];
                c.len = AT + 8 * BLOCK as u64 - c.start;
            }
            // The one that it hears waits for a third one from now on.
            let mut next = s.clone();
            let l = &mut next.tracks[1].lane;
            l.sound = sounding(&[Kind::CompPlus]);
            l.sound.modules[0].params[at] = on;
            l.routing.dynamics.key = keys[1];
            let whole = tests::excerpt(&s, AT, PARTS * BLOCK)?;
            let usual = steepest(&whole);
            let (mut out, mut seams) = (vec![], vec![]);
            let mut graph = Graph::new(&s.at_own(), AT, false)?;
            blocks(&mut graph, 12, &mut out)?;
            for to in [&next, &s] {
                seams.push(out.len());
                let new = Graph::new(&to.at_own(), 0, false)?;
                let wait = |g: &Graph| g.sources[0].rack.delay();
                assert_ne!(wait(&graph), wait(&new));
                graph = hand_over(&mut graph, new, &mut out)?;
                blocks(&mut graph, 12, &mut out)?;
            }
            for from in seams {
                let step = steepest(&out[from - 64..]) / usual;
                assert!(step < 1.3, "{kind:?} {ends}: {step:.2} times as steep");
                if !ends {
                    // What rings is at its older place beside the sound itself,
                    // and adds to that or takes away from it.
                    continue;
                }
                // Behind the block that ends and the one that begins.
                let part = from + 6 * BLOCK..from + 16 * BLOCK;
                let level = |x: &[f32]| x.iter().map(|x| x * x).sum::<f32>();
                let share = level(&out[part.clone()]) / level(&whole[part]);
                assert!((0.5..2.).contains(&share), "{kind:?}: {share}");
            }
        }
    }
    Ok(())
}

/// An edit by which written notes get played ones, and the next by which they are
/// written again, strike nothing that is held a second time. What ends or begins
/// before, between and after them does so as ever.
#[test]
fn no_held_note_notices_another_way_of_playing() -> Result<()> {
    let mut seq = chord()?.sequence()?.clone();
    let like = seq.notes[0];
    // The edits come at the ticks 455 and 507.
    for (tick, len, key) in [(0, 430, 50), (10, 480, 57), (20, 500, 60), (470, 200, 62), (480, 15, 67), (520, 300, 50)] {
        seq.notes.push(Note { tick, len, key, ..like });
    }
    seq.notes.sort_by_key(|n| (n.tick, n.key));
    let mut wrong = vec![];
    for (i, name) in modular::PRESETS.iter().enumerate() {
        if modular::preset_is_effect(i) || modular::preset_is_notes(i) {
            continue;
        }
        let mut s = song(Rate::FILE)?;
        s.tracks[0] = chord()?;
        s.tracks[0].lane.sequence = Some(seq.clone());
        s.tracks[0].lane.modular = modular::Patch::preset(i);
        let mut next = s.clone();
        let fx = &mut next.tracks[0].lane.sequence.as_mut().context("no notes")?.fx;
        // It moves nothing.
        fx.0.push(notefx::Device::new(notefx::Kind::Transpose));
        let off = apart(&s, &next)?;
        if off > 0. {
            wrong.push((name, off));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    Ok(())
}

/// A chord that is held until long after the edit.
fn chord() -> Result<session::Track> {
    let notes = vec![(0, 48, 100), (0, 55, 100), (0, 64, 100)];
    let mut chord = session::synth(120, notes, session::Voice::Sine, 0)?;
    let mut held = chord.sequence()?.clone();
    held.notes.iter_mut().for_each(|n| n.len = 4 * session::sequence::PPQ);
    chord.lane.sequence = Some(held);
    Ok(chord)
}
/// A device that plays what is held goes on doing so, whatever is edited, also
/// when it only comes then or something else on its track does.
#[test]
fn a_device_still_knows_which_keys_are_down() -> Result<()> {
    let mut by_keys = Module::new(Kind::Vocoder);
    let at = Kind::Vocoder.specs().iter().position(|s| s.name == "Key track");
    by_keys.params[at.context("no such setting")?] = 2.;
    let mut s = song(Rate::FILE)?;
    s.tracks[0] = chord()?;
    // A patch plays it for as long as it is held.
    let plays = |i: &usize| !modular::preset_is_effect(*i) && !modular::preset_is_notes(*i);
    let i = (0..modular::PRESETS.len()).find(plays).context("no patch plays")?;
    s.tracks[0].lane.modular = modular::Patch::preset(i);
    s.tracks[0].lane.sound = sounding(&[]);
    s.tracks[0].lane.sound.insert(None, by_keys)?;
    let next = elsewhere(&mut s);
    assert_eq!(apart(&s, &next)?, 0.);
    // The same sound as if it had been there from the start, once it has come in.
    let late = |patch: &Patch| -> Result<f32> {
        let mut before = s.clone();
        before.tracks[0].lane.sound = patch.clone();
        let (mut whole, mut heard) = (vec![], vec![]);
        blocks(&mut Graph::new(&s.at_own(), 4_000, false)?, PARTS, &mut whole)?;
        let mut graph = Graph::new(&before.at_own(), 4_000, false)?;
        blocks(&mut graph, PARTS / 2, &mut heard)?;
        graph = hand_over(&mut graph, Graph::new(&s.at_own(), 0, false)?, &mut heard)?;
        blocks(&mut graph, PARTS / 2 - 1, &mut heard)?;
        let from = whole.len().min(heard.len()) - 8 * BLOCK * 2;
        let power = |x: &[f32]| x[from..from + 8 * BLOCK * 2].iter().map(|x| x * x).sum::<f32>();
        Ok(power(&heard) / power(&whole))
    };
    let mut beside = s.tracks[0].lane.sound.clone();
    beside.insert(None, Module::new(Kind::Gain))?;
    for patch in [Patch::default(), sounding(&[Kind::Gain]), beside] {
        let share = late(&patch)?;
        assert!((0.8..1.25).contains(&share), "{share} of it is heard");
    }
    Ok(())
}

/// A device that a follower, a random series, a wave and a knob move gently, and
/// the same with the sheet of an older project that they stand for.
fn gently(kind: Kind) -> Result<[Session; 2]> {
    use sound::{Clock, Follower, Random, Route, Source};
    let mut p = sounding(&[kind, Kind::Saturator, Kind::Reverb]);
    p.macros[0] = 0.3;
    p.follower = Follower { gain_db: 12., ..Default::default() };
    p.random = Random { clock: Clock::Beats(0.25), smooth: 0.5, seed: 7 };
    let module = p.modules[0].id;
    let all = [(Source::Lfo1, 0.1), (Source::Follower, 0.2), (Source::Random, 0.15), (Source::Macro1, 0.1)];
    p.routes = all.map(|(source, depth)| Route { source, module, param: 0, depth }).into();
    let mut sheet = song(Rate::FILE)?;
    sheet.tracks[0].lane.sound = p;
    let mut today = sheet.clone();
    let said = today.bring_up_to_date();
    assert!(said.kept.is_empty() && today.tracks[0].lane.modulation.list.len() == 4, "{said:?}");
    Ok([sheet, today])
}
#[test]
fn what_moves_gently_notices_no_edit_elsewhere() -> Result<()> {
    for kind in [Kind::Gain, Kind::EqPlus] {
        for mut s in gently(kind)? {
            let next = elsewhere(&mut s);
            assert_eq!(apart(&s, &next)?, 0., "{kind:?}");
        }
    }
    Ok(())
}
/// Where its own chain is edited it goes on as the sheet does. A device that is
/// taken out of a chain has nothing of a sheet any more, so those are left out.
#[test]
fn what_moves_gently_goes_on_in_a_chain_that_is_edited() -> Result<()> {
    for kind in [Kind::Gain, Kind::EqPlus] {
        let away = ["into a container", "the first one gone", "all of them gone", "one for another"];
        for (name, change) in DEVICES.into_iter().filter(|d| !away.contains(&d.0)) {
            let heard = gently(kind)?.map(|s| {
                let mut next = s.clone();
                change(&mut next.tracks[0].lane.sound);
                let mut out = vec![];
                let mut graph = Graph::new(&s.at_own(), AT, false)?;
                for to in [&next, &s] {
                    blocks(&mut graph, 10, &mut out)?;
                    graph = hand_over(&mut graph, Graph::new(&to.at_own(), 0, false)?, &mut out)?;
                }
                blocks(&mut graph, 20, &mut out)?;
                Ok::<_, anyhow::Error>(out)
            });
            let [old, new] = heard;
            let (old, new) = (old?, new?);
            let far = old.iter().zip(&new).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
            assert!(old.iter().any(|x| x.abs() > 0.01) && far == 0., "{kind:?}, {name}: {far}");
        }
    }
    Ok(())
}
