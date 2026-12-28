// SPDX-License-Identifier: GPL-3.0-or-later
//! Containers, their chains and what is in them while it is deactivated, and
//! once it was bounced.
use super::*;
use crate::audio::{
    bounce::{Point as At, Spot as Channel},
    cue_tests::{hear, listen, rests},
    modulation::{Home, Kind as Mover, Modulator},
    plugins::Tap,
    routing::Key,
    sound::Kind as Sound,
};
use session::{
    bounce::{Order, Source as After, Tail, What},
    notefx::{Chain, Device, Kind as Note},
};

fn device(kind: Sound, settings: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    for (name, value) in settings {
        let at = kind.specs().iter().position(|s| s.name == *name);
        m.params[at.unwrap_or_else(|| panic!("{kind:?} has no {name}"))] = *value;
    }
    m
}
/// A synth in three layers. The first has a delay on the beat and a device with
/// a latency, the second devices on every band, and the third has two layers
/// of its own.
fn layers() -> Result<Session> {
    let mut a = layer("A", Voice::Saw);
    a.sound.enabled = true;
    a.sound
        .insert(None, device(Sound::DelayPlus, &[("Sync", 1.)]))?;
    a.sound.insert(None, Module::new(Sound::PitchPlus))?;
    let mut b = layer("B", Voice::Sine);
    b.sound.enabled = true;
    let mut split = Module::new(Sound::BandSplit);
    for (i, chain) in split.chains.iter_mut().enumerate() {
        let one = |k: f32| Module::layer(vec![device(Sound::Gain, &[("Gain", -k)])]);
        let mut all = Module::new(Sound::Layers);
        all.chains = vec![vec![one(3. + i as f32), one(9.)]];
        *chain = vec![all];
    }
    b.sound.insert(None, split)?;
    let mut c = layer("C", Voice::Saw);
    let mut inner = Rig::new(Kind::Layers);
    inner.cells.clear();
    inner.add(layer("D", Voice::Saw));
    inner.add(layer("E", Voice::Sine));
    inner.cells[1].bounds = [60, 127, 1, 127];
    c.rig = Some(Box::new(inner));
    let mut t = with(keys(SOME, Voice::Saw)?, Kind::Layers, vec![a, b, c]);
    t.lane.routing.id = 1;
    let mut s = of(vec![t]);
    // A modulator on the track that reaches into the first layer.
    let to = Param::Within {
        cell: rig(&mut s).cells[0].id,
        param: Box::new(Param::Volume),
    };
    let own = &mut s.tracks[0].lane.modulation;
    let id = own.add(Modulator::new(Mover::Lfo, Home::Rig))?;
    own.connect(id, 0, to, -0.6, String::new())?;
    s.check_whole()?;
    Ok(s)
}
fn inner(s: &mut Session) -> &mut Rig {
    rig(s).cells[2].lane.rig.as_deref_mut().unwrap()
}
fn delay(s: &Session) -> Result<u64> {
    Ok(Graph::new(s, 0, false)?.delay())
}

#[test]
fn a_deactivated_layer_or_container_is_not_there() -> Result<()> {
    let whole = layers()?;
    assert!(delay(&whole)? > 0);
    // As good as switched off, and without its latency.
    let mut s = whole.clone();
    let mut without = whole.clone();
    rig(&mut without).cells[0].on = false;
    assert!(rests(&mut s, &without, "a layer", |s, off| {
        rig(s).cells[0].off = off;
    })?);
    rig(&mut s).cells[0].off = true;
    assert_eq!(delay(&s)?, 0);
    // One further in, and a container in a layer.
    let mut s = whole.clone();
    let mut without = whole.clone();
    inner(&mut without).cells[0].on = false;
    assert!(rests(&mut s, &without, "an inner layer", |s, off| {
        inner(s).cells[0].off = off;
    })?);
    let mut without = whole.clone();
    rig(&mut without).cells[2].on = false;
    assert!(rests(&mut s, &without, "an inner container", |s, off| {
        inner(s).off = off;
    })?);
    // All of it: no instrument of the program steps in.
    let mut without = whole.clone();
    rig(&mut without)
        .cells
        .iter_mut()
        .for_each(|c| c.on = false);
    let mut s = whole.clone();
    assert!(rests(&mut s, &without, "a container", |s, off| {
        rig(s).off = off;
    })?);
    rig(&mut s).off = true;
    assert_eq!(loud(&render(&s)?), 0.);
    assert_eq!(delay(&s)?, 0);
    // The rest of the track is still there.
    assert!(!s.tracks[0].awake().lane.rest.track);
    Ok(())
}
#[test]
fn devices_in_containers_are_deactivated_by_themselves() -> Result<()> {
    let whole = layers()?;
    for (what, cell, at) in [("a delay", 0, 0), ("a late device", 0, 1)] {
        let mut without = whole.clone();
        rig(&mut without).cells[cell].lane.sound.modules.remove(at);
        let mut s = whole.clone();
        assert!(rests(&mut s, &without, what, |s, off| {
            rig(s).cells[cell].lane.sound.modules[at].off = off;
        })?);
    }
    // A layer in one band. The other bands stay as they are, also when both
    // layers of the band rest.
    for band in 0..3 {
        for count in 1..=2 {
            let bands = |s: &mut Session, f: &dyn Fn(&mut Module)| {
                let split = &mut rig(s).cells[1].lane.sound.modules[0];
                split.chains[band][0].chains[0][..count]
                    .iter_mut()
                    .for_each(f);
            };
            let mut without = whole.clone();
            bands(&mut without, &|m| m.on = false);
            let mut s = whole.clone();
            rests(&mut s, &without, "layers of a band", |s, off| {
                bands(s, &|m| m.off = off);
            })?;
        }
    }
    // The container in a band: its input goes on, as with any device.
    let mut without = whole.clone();
    rig(&mut without).cells[1].lane.sound.modules[0].chains[1].clear();
    let mut s = whole.clone();
    assert!(rests(&mut s, &without, "layers in a band", |s, off| {
        rig(s).cells[1].lane.sound.modules[0].chains[1][0].off = off;
    })?);
    Ok(())
}
#[test]
fn a_deactivated_layer_of_a_selector_still_has_its_turn() -> Result<()> {
    for mode in [
        Mode::Hand,
        Mode::Turn,
        Mode::Random,
        Mode::Keys,
        Mode::Velocity,
    ] {
        let mut s = selector(SOME, mode, 3)?;
        let mut without = s.clone();
        rig(&mut without).cells[1].on = false;
        rests(&mut s, &without, "a choice", |s, off| {
            rig(s).cells[1].off = off;
        })?;
    }
    Ok(())
}
#[test]
fn note_effects_in_containers_can_be_deactivated() -> Result<()> {
    let mut whole = layers()?;
    let mut all = Device::new(Note::Layers);
    let mut up = Device::new(Note::Transpose);
    up.put(0, 7);
    let first = Device::layer(vec![up, Device::new(Note::Echo)]);
    let second = Device::layer(vec![Device::new(Note::Chord)]);
    all.chains = vec![Chain(vec![first, second])];
    let q = whole.tracks[0].lane.sequence.as_mut().unwrap();
    q.fx.0 = vec![all];
    fn fx(s: &mut Session) -> &mut Device {
        &mut s.tracks[0].lane.sequence.as_mut().unwrap().fx.0[0]
    }
    fn layer(s: &mut Session, i: usize) -> &mut Device {
        &mut fx(s).chains[0].0[i]
    }
    let mut without = whole.clone();
    layer(&mut without, 0).on = false;
    assert!(rests(
        &mut whole,
        &without,
        "a layer of notes",
        |s, off| {
            layer(s, 0).off = off;
        }
    )?);
    let mut without = whole.clone();
    layer(&mut without, 0).chains[0].0[1].on = false;
    assert!(rests(&mut whole, &without, "an echo in it", |s, off| {
        layer(s, 0).chains[0].0[1].off = off;
    })?);
    let mut without = whole.clone();
    fx(&mut without).on = false;
    assert!(rests(&mut whole, &without, "all layers", |s, off| {
        fx(s).off = off;
    })?);
    Ok(())
}
#[test]
fn a_deactivated_pad_takes_its_chain_along() -> Result<()> {
    use crate::audio::instruments::{Kind as Player, Patch};
    let mut p = Patch::new(Player::Drums);
    (0..16).for_each(|i| p.dress(i, 1 + i));
    let list: Vec<_> = (36..44).map(|k| (k, 100)).collect();
    let mut t = keys(&list, Voice::Saw)?;
    let mut q = t.lane.sequence.take().unwrap();
    q.play_with(p);
    t = session::sequence::instrument_track("Kit".into(), q, 0, vec![])?;
    let mut chains = Rig::new(Kind::Pads);
    chains.cells.clear();
    chains.add(layer("Chain", Voice::Saw));
    chains.cells[0].pad = Some(3);
    assert!(chains.valid());
    t.lane.rig = Some(Box::new(chains));
    let mut s = of(vec![t]);
    let mut without = s.clone();
    rig(&mut without).cells[0].on = false;
    let q = without.tracks[0].lane.sequence.as_mut().unwrap();
    q.patch.as_mut().unwrap().rest_pad(3, true);
    assert!(rests(&mut s, &without, "a pad", |s, off| {
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.patch.as_mut().unwrap().rest_pad(3, off);
    })?);
    // The chain alone.
    rests(&mut s, &without, "a chain of a pad", |s, off| {
        rig(s).cells[0].off = off;
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.patch.as_mut().unwrap().rest_pad(3, off);
    })?;
    Ok(())
}
#[test]
fn plugins_in_a_deactivated_layer_are_let_go() -> Result<()> {
    let _dir = setup();
    let mut s = layers()?;
    for l in [0, 1] {
        let l = &mut rig(&mut s).cells[l].lane.sound;
        l.insert(None, Module::host(studio("late")))?;
    }
    let l = &mut inner(&mut s).cells[0].lane.sound;
    l.enabled = true;
    l.insert(None, Module::host(studio("late")))?;
    s.settle_plugins();
    let loaded = |s: &Session| hosted::load(&s.awake()).len();
    assert_eq!(loaded(&s), 3);
    rig(&mut s).cells[0].off = true;
    assert_eq!(loaded(&s), 2);
    let seats = s.seats();
    let off = |k: usize| s.plugin_rests(seats[k].0);
    assert_eq!([off(0), off(1), off(2)], [true, false, false]);
    inner(&mut s).off = true;
    assert_eq!(loaded(&s), 1);
    rig(&mut s).off = true;
    assert_eq!(loaded(&s), 0);
    let seats = s.seats();
    assert!(seats.iter().all(|x| s.plugin_rests(x.0)));
    Ok(())
}
#[test]
fn projects_with_deactivated_layers_are_the_same_on_any_number_of_threads() -> Result<()> {
    let mut s = layers()?;
    rig(&mut s).cells[0].off = true;
    let split = &mut rig(&mut s).cells[1].lane.sound.modules[0];
    split.chains[0][0].chains[0][1].off = true;
    let want = mix(&s, 60_000)?;
    for threads in [2, 3, 4, 8] {
        let mut g = Graph::new(&s, 0, false)?;
        g.pool = Pool::offline(threads);
        close(&want, &run(&mut g, 60_000)?, 0.);
    }
    Ok(())
}

// ------------------------------------------------------------------- bounces

fn order(point: At, i: usize) -> Order {
    Order {
        what: What::Spots(vec![Channel::Track(i)], None),
        point,
        tail: Tail::Silent,
        returns: false,
    }
}
fn printed(s: &Session, o: &Order, inside: bool) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let takes = s.print(o, inside, dir.path(), &Default::default())?;
    let mut new = s.clone();
    match inside {
        true => new.in_place(&takes)?,
        false => drop(new.onto_tracks(&takes, After::Mute)?),
    }
    new.check_whole()?;
    Ok(new)
}
/// The first may go on behind the second, which is what was there before: a tail
/// that was cut off at the end of the song is printed whole.
fn alike(a: &[f32], b: &[f32], what: &str) {
    let at = |x: &[f32], i: usize| x.get(i).copied().unwrap_or(0.);
    let far = (0..b.len()).find(|&i| (at(a, i) - at(b, i)).abs() > 2e-5);
    assert_eq!(far.map(|i| (i / 2, at(a, i), at(b, i))), None, "{what}");
}
fn bend(s: &mut Session) -> Result<()> {
    use session::tempo::{parts, Bpm, Meter, Point as Beat};
    let point = |beat, bpm, ramp| Beat {
        at: parts(beat),
        bpm: Bpm::near(bpm),
        ramp,
    };
    let meter = |beat, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[point(0., 120., true), point(3., 84., false)],
        &[meter(0., 3, 4), meter(3., 5, 8)],
    )?;
    s.refit_audio()?;
    s.check_whole()
}
#[test]
fn a_bounce_takes_a_container_with_all_that_is_in_it() -> Result<()> {
    for winds in [false, true] {
        let mut s = layers()?;
        if winds {
            bend(&mut s)?;
        }
        let was = render(&s)?;
        assert!(loud(&was) > 0.05);
        for point in At::ALL {
            let what = format!("{point:?}, {winds}");
            let mut new = printed(&s, &order(point, 0), true)?;
            alike(&render(&new)?, &was, &what);
            // It rests as a whole, and keeps what it was.
            let now = rig(&mut new);
            assert!(now.off);
            now.off = false;
            assert!(now == rig(&mut s), "{what}");
            // Active again there are no notes for it, and the audio goes on.
            alike(&render(&new)?, &was, &what);
            alike(
                &render(&printed(&s, &order(point, 0), false)?)?,
                &was,
                &what,
            );
        }
    }
    Ok(())
}
#[test]
fn a_bounce_takes_what_is_struck_by_the_sound_of_a_track() -> Result<()> {
    let s = struck_twice()?;
    let was = render(&s)?;
    for point in At::ALL {
        let mut new = printed(&s, &order(point, 0), true)?;
        assert!(rig(&mut new).off);
        alike(&render(&new)?, &was, &format!("{point:?}"));
    }
    Ok(())
}
fn struck_twice() -> Result<Session> {
    beside::struck(&[(6_000, 0.5), (18_000, 0.9)], vec![layer("A", Voice::Saw)])
}
/// One track with keys, and one whose layers take them from there.
fn taking() -> Result<Session> {
    let mut s = layers()?;
    let mut b = with(
        keys(&[], Voice::Saw)?,
        Kind::Layers,
        vec![layer("F", Voice::Saw)],
    );
    b.lane.routing.id = 2;
    let mut from = Device::new(Note::Receiver);
    from.put(0, 1);
    let mut layers = Device::new(Note::Layers);
    layers.chains = vec![Chain(vec![Device::layer(vec![from])])];
    b.lane.sequence.as_mut().unwrap().fx.0 = vec![layers];
    s.tracks.push(b);
    s.check_whole()?;
    Ok(s)
}
#[test]
fn tracks_that_take_notes_are_bounced_with_them() -> Result<()> {
    let mut s = taking()?;
    let both = render(&s)?;
    s.tracks[0].lane.mute = true;
    let was = render(&s)?;
    assert!(loud(&was) > 0.05 && was != both);
    for point in At::ALL {
        let what = format!("{point:?}");
        alike(&render(&printed(&s, &order(point, 1), true)?)?, &was, &what);
        alike(
            &render(&printed(&s, &order(point, 1), false)?)?,
            &was,
            &what,
        );
    }
    // The other one is needed for its notes, so it cannot lose them.
    let why = printed(&s, &order(At::Devices, 0), true).err().unwrap();
    assert!(why.to_string().contains("follow the notes of"), "{why}");
    s.tracks[0].lane.mute = false;
    alike(
        &render(&printed(&s, &order(At::Devices, 0), false)?)?,
        &both,
        "beside",
    );
    // Unless nobody takes them any more.
    let q = s.tracks[1].lane.sequence.as_mut().unwrap();
    q.fx.0[0].chains[0].0[0].off = true;
    printed(&s, &order(At::Devices, 0), true)?;
    Ok(())
}
#[test]
fn receivers_hear_nothing_of_a_deactivated_track() -> Result<()> {
    let mut s = taking()?;
    let mut ear = Module::new(Sound::Receiver);
    ear.tap = Some(Tap {
        key: Key::Track(1),
        pre: false,
        first: false,
    });
    ear.params[1] = 1.;
    let l = &mut rig(&mut s).cells[0].lane;
    assert!(l.sound.enabled);
    let l = &mut s.tracks[1].lane.rig.as_mut().unwrap().cells[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, ear)?;
    s.check_whole()?;
    let whole = render(&s)?;
    // A track with both is bounced as it sounds, wherever that is.
    alike(
        &render(&printed(&s, &order(At::Devices, 1), true)?)?,
        &whole,
        "both",
    );
    s.tracks[0].lane.rest.track = true;
    assert_eq!(loud(&render(&s)?), 0.);
    s.tracks[0].lane.rest.track = false;
    assert!(render(&s)? == whole);
    Ok(())
}
#[test]
fn a_receiver_does_not_bring_the_cue_of_the_other_track() -> Result<()> {
    let mut s = taking()?;
    s.tracks[0].lane.routing.cue = true;
    let (_p, mut out) = listen(&s, true)?;
    let cued = hear(&mut out, 4, 40);
    // Without the one that listens, the cue is the same.
    s.tracks[1].lane.mute = true;
    let (_p, mut out) = listen(&s, true)?;
    let alone = hear(&mut out, 4, 40);
    assert!(loud(&cued[2]) > 0.05);
    assert!(cued[2..] == alone[2..] && cued[..2] != alone[..2]);
    // And the one that listens can be cued by itself.
    s.tracks[0].lane.routing.cue = false;
    s.tracks[1].lane.routing.cue = true;
    let (_p, mut out) = listen(&s, true)?;
    let other = hear(&mut out, 4, 40);
    assert!(loud(&other[2]) > 0.05 && other[2] != alone[2]);
    Ok(())
}
#[test]
fn a_curve_into_a_deactivated_layer_moves_nothing_else() -> Result<()> {
    let mut s = layers()?;
    for k in 0..3 {
        let cell = rig(&mut s).cells[k].id;
        let to = Param::Within {
            cell,
            param: Box::new(Param::Balance),
        };
        s.tracks[0].lane.curves.push(Curve {
            param: to,
            label: String::new(),
            points: vec![
                Point::new(0, 0., Shape::Linear),
                Point::new(50_000, 1., Shape::Linear),
            ],
        });
    }
    s.check_whole()?;
    let mut without = s.clone();
    rig(&mut without).cells[1].on = false;
    assert!(rests(
        &mut s,
        &without,
        "a layer with a curve",
        |s, off| {
            rig(s).cells[1].off = off;
        }
    )?);
    Ok(())
}
/// Every sound device, in a layer of a band: deactivated it is as good as not
/// there, with its latency and what it hears.
#[test]
fn every_device_rests_in_a_band_of_a_split() -> Result<()> {
    let slow = cfg!(debug_assertions);
    let all = Sound::ALL.into_iter().enumerate();
    let all = all.filter(|(_, k)| !matches!(k, Sound::Split | Sound::Layer | Sound::Plugin));
    for (n, kind) in all.step_by(if slow { 9 } else { 1 }) {
        let make = |m: Vec<Module>| -> Result<Session> {
            let mut t = keys(SOME, Voice::Saw)?;
            let mut split = Module::new(Sound::BandSplit);
            let mut all = Module::new(Sound::Layers);
            all.chains = vec![vec![Module::layer(m), Module::layer(vec![])]];
            split.chains[n % 3] = vec![all];
            t.lane.sound.enabled = true;
            t.lane.sound.insert(None, split)?;
            Ok(of(vec![t]))
        };
        let mut m = Module::new(kind);
        // As far from doing nothing as a turn of every setting takes it.
        for (v, s) in m.params.iter_mut().zip(kind.specs()) {
            if s.later && s.stepped() {
                *v = s.max;
            }
        }
        m.off = true;
        let (rested, without) = (make(vec![m])?, make(vec![])?);
        assert_eq!(delay(&rested)?, delay(&without)?, "{kind:?}");
        assert_eq!(render(&rested)?, render(&without)?, "{kind:?}");
    }
    Ok(())
}
