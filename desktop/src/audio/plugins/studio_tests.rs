// SPDX-License-Identifier: GPL-3.0-or-later
//! Hosted plug-ins in a mix, with the synthetic ones of `studio_clap.c`.
use super::{tests::setup, *};
use crate::{
    audio::{
        automation::{self, Owner, Param as Auto, Point, Shape},
        routing::{self, Key, Output as Way},
        sound::{Kind, Module, Patch, Route, Routing, Source as Mover},
        tests::render,
        Graph, BLOCK,
    },
    session::{
        self,
        hosted::{self, Seat, Spot},
        Session,
    },
};

/// The file with all of them, built once for all tests of a run.
fn file() -> &'static Path {
    static FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FILE.get_or_init(|| {
        // Left in the build folder, so nothing piles up from run to run.
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name("studio-plugins");
        fs::create_dir_all(&dir).unwrap();
        for old in fs::read_dir(&dir).unwrap().flatten() {
            let _ = fs::remove_file(old.path());
        }
        let name = format!("Studio-{}.clap", std::process::id());
        super::tests::compile(&dir, "studio_clap.c", &name)
    })
}
/// One of them, approved for this test.
pub(crate) fn studio(name: &str) -> Plugin {
    studio_of(file(), name)
}
pub(crate) fn studio_of(file: &Path, name: &str) -> Plugin {
    let id = match name.contains('.') || name.len() == 32 {
        true => name.to_string(),
        false => format!("org.trackcraft.studio.{name}"),
    };
    let mut found = Plugin::inspect(file, Some(&id), true).unwrap();
    let mut plugin = found.remove(0);
    plugin.renew();
    plugin
}
/// A song of audio tracks, each with a signal of its own.
pub(super) fn song(tracks: usize, frames: u64) -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for t in 0..tracks {
        s.tracks.push(session::create(format!("Track {t}"), |w| {
            for i in 0..frames {
                let x = ((i * 7919 + t as u64 * 311) % 601) as f32 / 1200. - 0.25;
                w.write_sample(x)?;
                w.write_sample(x / -2.)?;
            }
            Ok(())
        })?);
        (s.tracks[t].lane.volume, s.tracks[t].lane.pan) = (1., 0.);
    }
    Ok(s)
}
pub(super) fn track(i: usize) -> Owner {
    Owner::Track(i)
}
pub(crate) fn put(s: &mut Session, to: Owner, plugin: &Plugin) -> Result<Seat> {
    let seat = hosted::insert(s, to, plugin.clone(), None)?;
    s.settle_plugins();
    Ok(seat)
}
pub(super) fn set(s: &mut Session, seat: Seat, param: u32, value: f64) {
    s.plugin_mut(seat)
        .unwrap()
        .set(1000 + param, value)
        .unwrap();
}
pub(super) fn close(a: &[f32], b: &[f32], room: f32) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!((x - y).abs() <= room, "sample {i}: {x} and {y}");
    }
}

#[test]
fn a_latent_plugin_stays_in_step_wherever_it_is() -> Result<()> {
    let _dir = setup();
    let late = studio("late");
    assert_eq!(late.latency(Rate::FILE), 100);
    let mut s = song(3, 9000)?;
    let group = s.routing.add("Group")?;
    s.tracks[1].lane.routing.output = Way::Bus(group);
    let plain = render(&s)?;
    // Alone, twice, in front of a device that is late itself, inside of a
    // split beside an empty chain, on a bus, and on the whole mix.
    put(&mut s, track(0), &late)?;
    close(&plain, &render(&s)?, 0.);
    let second = put(&mut s, track(0), &late)?;
    set(&mut s, second, 0, 1234.);
    s.tracks[0].lane.sound.insert(None, {
        let mut m = Module::new(Kind::PitchPlus);
        let at = m.kind.specs().iter().position(|s| s.name == "Pitch");
        m.params[at.unwrap()] = 0.;
        m
    })?;
    let split = s.tracks[2]
        .lane
        .sound
        .insert(None, Module::new(Kind::Split))?;
    s.tracks[2].lane.sound.enabled = true;
    s.tracks[2]
        .lane
        .sound
        .nest(split, 1, Module::host(late.clone()))?;
    let bus = put(&mut s, Owner::Bus(group), &late)?;
    set(&mut s, bus, 0, 777.);
    let mix = s.routing.whole_mix()?;
    put(&mut s, Owner::Bus(mix), &late)?;
    s.settle_plugins();
    routing::check(&s)?;
    close(&plain, &render(&s)?, 1e-5);
    // And with a loop, from the middle of the song.
    let mut dry = Graph::new(&song(3, 9000)?, 8000, true)?;
    let mut wet = Graph::new(&s, 8000, true)?;
    let (mut a, mut b) = ([[0.; 2]; BLOCK], [[0.; 2]; BLOCK]);
    for _ in 0..40 {
        assert_eq!(dry.block(&mut a)?, wet.block(&mut b)?);
        close(a.as_flattened(), b.as_flattened(), 1e-5);
    }
    // Stems still add up to the mix.
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("mix.stems");
    s.routing.main = 0;
    crate::audio::export(&s, &folder)?;
    let whole = render(&s)?;
    let mut sum = vec![0f32; whole.len()];
    for file in fs::read_dir(&folder)?
        .flatten()
        .filter(|f| f.path().is_file())
    {
        let wav = hound::WavReader::open(file.path())?;
        for (y, x) in sum.iter_mut().zip(wav.into_samples::<f32>()) {
            *y += x?;
        }
    }
    close(&whole, &sum, 1e-5);
    Ok(())
}

/// Devices around a plug-in sound the very same as without it, though they run
/// in whole blocks then.
#[test]
fn devices_beside_a_plugin_sound_as_before() -> Result<()> {
    let _dir = setup();
    let mut through = studio("late");
    through.set(1000, 0.)?;
    let through = through.refresh()?;
    assert_eq!(through.latency(Rate::FILE), 0);
    let mut s = song(2, 30_000)?;
    s.timing(session::Marker {
        frame: 12_345,
        bpm: 97.into(),
        meter: 3,
    })?;
    for preset in 0..4 {
        let l = &mut s.tracks[0].lane;
        l.sound = Patch::preset(preset);
        for kind in [
            Kind::ReverbPlus,
            Kind::EqPlus,
            Kind::Flanger,
            Kind::FreqSplit,
        ] {
            if l.sound.len() < 8 {
                l.sound.insert(None, Module::new(kind))?;
            }
        }
        l.sound.routes.push(Route {
            source: Mover::Follower,
            module: l.sound.modules[0].id,
            param: 1,
            depth: 0.3,
        });
        assert!(l.sound.valid());
        let gain = Auto::Module {
            module: l.sound.modules[0].id,
            kind: l.sound.modules[0].kind,
            param: 0,
        };
        let line = vec![
            Point::new(0, 0.2, Shape::Linear),
            Point::new(20_000, 0.9, Shape::Linear),
        ];
        automation::store(&mut s, track(0), &gain, line)?;
        let plain = render(&s)?;
        // Between, before and behind them, and in the first chain of a split.
        let mut with = s.clone();
        let sound = &mut with.tracks[0].lane.sound;
        sound.insert(Some(0), Module::host(through.clone()))?;
        let split = (0..sound.len()).find(|i| sound.module(*i).unwrap().kind.splits());
        if let Some(at) = split {
            sound.nest(at, 0, Module::host(through.clone()))?;
        }
        with.settle_plugins();
        let mixed = render(&with)?;
        assert!(plain.iter().any(|x| x.abs() > 0.01));
        close(&plain, &mixed, 0.);
        automation::remove(&mut s, track(0), &gain);
    }
    Ok(())
}

#[test]
fn side_chains_hear_tracks_and_buses_around_their_faders() -> Result<()> {
    let _dir = setup();
    let listen = studio("listen");
    assert!(listen.has().side);
    let mut s = song(3, 6000)?;
    let apart = |s: &Session, i: usize| -> Result<Vec<f32>> {
        let mut one = s.clone();
        let keep = one.tracks.remove(i);
        one.tracks = vec![keep];
        one.tracks[0].lane.sound = Patch::default();
        one.tracks[0].lane.routing = Default::default();
        render(&one)
    };
    let own = apart(&s, 1)?;
    s.tracks[0].lane.volume = 0.5;
    let quiet = apart(&s, 0)?;
    s.tracks[0].lane.routing.output = Way::Off;
    s.tracks[2].lane.routing.output = Way::Off;
    let seat = put(&mut s, track(1), &listen)?;
    let sum = |by: f32| -> Vec<f32> { own.iter().zip(&quiet).map(|(x, y)| x + y * by).collect() };
    // Without a key it hears nothing.
    close(&own, &render(&s)?, 0.);
    let key = routing::track_key(&mut s, 0)?;
    for (pre, by) in [(false, 1.), (true, 2.)] {
        s.plugin_mut(seat).unwrap().key = Some(Tap {
            key,
            pre,
            first: false,
        });
        routing::check(&s)?;
        close(&sum(by), &render(&s)?, 1e-6);
    }
    // Two of them with keys of their own, one of which is later.
    let bus = s.routing.add("Late")?;
    put(&mut s, Owner::Bus(bus), &studio("late"))?;
    s.tracks[2].lane.routing.output = Way::Bus(bus);
    let third = {
        let mut one = s.clone();
        one.tracks = vec![s.tracks[2].clone()];
        one.routing = Default::default();
        one.tracks[0].lane.routing = Default::default();
        render(&one)?
    };
    // The bus is only heard through the side-chain.
    s.routing.buses[0].output = Way::Off;
    let other = put(&mut s, track(1), &listen)?;
    s.plugin_mut(other).unwrap().key = Some(Tap {
        key: Key::Bus(bus),
        pre: false,
        first: false,
    });
    let want: Vec<f32> = sum(2.).iter().zip(&third).map(|(x, y)| x + y).collect();
    close(&want, &render(&s)?, 1e-6);
    // On a bus as well.
    let mut t = s.clone();
    t.tracks[1].lane.sound = Patch::default();
    let group = t.routing.add("Group")?;
    t.tracks[1].lane.routing.output = Way::Bus(group);
    let seat = put(&mut t, Owner::Bus(group), &listen)?;
    t.plugin_mut(seat).unwrap().key = Some(Tap {
        key: Key::Bus(bus),
        pre: true,
        first: false,
    });
    let want: Vec<f32> = own.iter().zip(&third).map(|(x, y)| x + y).collect();
    close(&want, &render(&t)?, 1e-6);
    // Nobody can listen to what he feeds.
    t.plugin_mut(seat).unwrap().key = Some(Tap {
        key: Key::Bus(group),
        pre: false,
        first: false,
    });
    let error = routing::check(&t).unwrap_err().to_string();
    assert!(error.contains("feed back"), "{error}");
    s.tracks[0].lane.routing.output = Way::Bus(bus);
    s.tracks[2].lane.routing.output = Way::Master;
    let back = put(&mut s, track(0), &listen)?;
    s.plugin_mut(back).unwrap().key = Some(Tap {
        key: Key::Bus(bus),
        pre: false,
        first: false,
    });
    assert!(routing::check(&s).is_err() && Graph::new(&s, 0, false).is_err());
    // A key that goes away lets go.
    s.tracks[0].lane.routing.output = Way::Master;
    routing::remove_bus(&mut s, bus)?;
    assert_eq!(s.plugin(back).unwrap().key, None);
    Ok(())
}

pub(super) fn notes(list: &[(u32, u8, u32, u8)]) -> Result<session::Track> {
    let mut q = session::Sequence::new(120, 1);
    q.notes = list
        .iter()
        .map(|&(tick, key, len, velocity)| session::Note {
            tick,
            key,
            len,
            velocity,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    let mut t = session::sequence_track("Keys".into(), q, session::Voice::Sine, 0, &[])?;
    t.lane.volume = 1.;
    Ok(t)
}
fn left(pcm: &[f32]) -> Vec<f32> {
    pcm.iter().step_by(2).copied().collect()
}
fn right(pcm: &[f32]) -> Vec<f32> {
    pcm.iter().skip(1).step_by(2).copied().collect()
}

#[test]
fn further_outputs_sound_on_tracks_of_their_own() -> Result<()> {
    let _dir = setup();
    let multi = studio("multi");
    assert_eq!(multi.has().outs.len(), 3);
    let mut s = song(1, 6000)?;
    // One key for each output, all through the bar.
    let bar = session::BAR;
    let keys: Vec<_> = (0..4).map(|k| (0, 60 + k, bar, 127)).collect();
    s.tracks.push(notes(&keys)?);
    put(&mut s, track(1), &multi)?;
    let main = render(&s)?;
    let made = s.spread_outputs(1)?;
    assert_eq!(made, [2, 3, 4]);
    let names: Vec<_> = s.tracks[2..].iter().map(|t| t.lane.name.clone()).collect();
    assert_eq!(names, ["Bass", "Multi 3", "Surround"]);
    assert!(s.spread_outputs(1).is_err());
    assert_eq!((s.outs_of(1), s.feeder(3)), (3, Some((1, 1))));
    let whole = render(&s)?;
    assert_eq!(whole.len(), main.len());
    // Mono on both sides, stereo as it is, and six channels folded.
    let (l, r) = (0.5f32.sqrt(), 0.5f32.sqrt());
    let wide = (1. + l / 3. + l / 5., 0.5 + r / 3. + r / 6.);
    let more = (1. + 1. + wide.0, 1. + 0.5 + wide.1);
    for (i, (x, y)) in whole.chunks(2).zip(main.chunks(2)).enumerate() {
        let far = (x[0] - y[0] - more.0)
            .abs()
            .max((x[1] - y[1] - more.1).abs());
        assert!(far < 1e-5, "frame {i}: {x:?} over {y:?}");
    }
    // They are tracks like any other, in step whatever else is late.
    s.tracks[3].lane.volume = 0.5;
    let seat = put(&mut s, track(2), &studio("late"))?;
    set(&mut s, seat, 0, 300.);
    put(&mut s, track(1), &studio("late"))?;
    s.tracks[4].lane.mute = true;
    let less = render(&s)?;
    for (i, (x, y)) in less.chunks(2).zip(main.chunks(2)).enumerate() {
        let far = (x[0] - y[0] - 1.5).abs().max((x[1] - y[1] - 1.25).abs());
        assert!(far < 1e-5, "frame {i}: {x:?} over {y:?}");
    }
    // Muting the instrument, or closing its fader, leaves the tracks of its
    // further outputs alone.
    let mut rest = s.clone();
    rest.tracks[1].lane.volume = 0.;
    let closed = render(&rest)?;
    rest.tracks[1].lane.volume = 1.;
    rest.tracks[1].lane.mute = true;
    let rest = render(&rest)?;
    close(&closed, &rest, 1e-6);
    let mut without = s.clone();
    without.tracks[1].lane.mute = true;
    without.tracks[3].lane.mute = true;
    let without = render(&without)?;
    for (i, (x, y)) in rest.chunks(2).zip(without.chunks(2)).enumerate() {
        let far = (x[0] - y[0] - 0.5).abs().max((x[1] - y[1] - 0.25).abs());
        assert!(far < 1e-5, "frame {i}: {x:?} over {y:?}");
    }
    // Heard on its own as well.
    let mut alone = s.clone();
    alone.tracks[3].lane.solo = true;
    for (i, x) in render(&alone)?.chunks(2).enumerate() {
        let far = (x[0] - 0.5).abs().max((x[1] - 0.25).abs());
        assert!(far < 1e-5, "frame {i}: {x:?}");
    }
    // Another order changes nothing, and a project keeps the connection.
    s.tracks.swap(1, 3);
    close(&less, &render(&s)?, 1e-6);
    let path = tempfile::tempdir()?.path().join("outs.tcs");
    fs::create_dir_all(path.parent().unwrap())?;
    s.save(&path, false)?;
    close(&less, &render(&Session::open(&path)?)?, 1e-6);
    Ok(())
}

/// Plug-ins in every place there is, with side-chains, further outputs, note
/// effects and modulators. The mix is the same bit by bit for any number of
/// threads, in an export and while it plays.
#[test]
fn a_mix_full_of_plugins_is_the_same_on_any_number_of_threads() -> Result<()> {
    use crate::audio::{
        graph_tests::assert_same,
        modulation::{all_mut, assign, Home, Kind as Sway, Modulator},
        pool::FORCED,
        Playback, RATE,
    };
    let dir = setup();
    let mut s = song(4, 24_000)?;
    s.tracks.push(notes(&[
        (0, 60, 480, 100),
        (480, 63, 480, 80),
        (960, 62, 900, 127),
    ])?);
    put(&mut s, track(4), &studio("octave"))?;
    put(&mut s, track(4), &studio("multi"))?;
    let outs = s.spread_outputs(4)?;
    assert_eq!(outs, [5, 6, 7]);
    let key = routing::track_key(&mut s, 0)?;
    let listens = |s: &mut Session, to: Owner, key: Key, pre: bool| -> Result<()> {
        let seat = put(s, to, &studio("listen"))?;
        s.plugin_mut(seat).context("gone")?.key = Some(Tap {
            key,
            pre,
            first: false,
        });
        Ok(())
    };
    // Two on one track that listen to the same get it once each.
    let own = render(&s)?;
    listens(&mut s, track(1), key, false)?;
    let one = render(&s)?;
    listens(&mut s, track(1), key, false)?;
    let two = render(&s)?;
    let twice = own.iter().zip(&one).map(|(a, b)| b + (b - a));
    close(&twice.collect::<Vec<_>>(), &two, 1e-5);
    let group = s.routing.add("Group")?;
    let late = s.routing.add("Late")?;
    for i in [1, 2, 4] {
        s.tracks[i].lane.routing.output = Way::Bus(group);
    }
    s.tracks[outs[1]].lane.routing.output = Way::Bus(late);
    s.tracks[3].lane.routing.sends = vec![routing::Send {
        bus: late,
        level: 0.7,
        pre: true,
    }];
    put(&mut s, Owner::Bus(late), &studio("late"))?;
    put(&mut s, track(2), &studio("late"))?;
    listens(&mut s, track(3), Key::Bus(group), true)?;
    listens(&mut s, Owner::Bus(late), Key::Bus(group), false)?;
    listens(&mut s, track(outs[0]), key, true)?;
    let main = s.routing.whole_mix()?;
    put(&mut s, Owner::Bus(main), &studio("mono"))?;
    // One that is moved, and one that was moved by hand.
    let gain = Plugin::approve(&super::tests::build(dir.path(), "clap", &[]))?;
    let seat = put(&mut s, track(2), &gain)?;
    let Spot::Module(module) = seat.spot else {
        panic!("{seat:?}");
    };
    let m = Modulator::new(Sway::Lfo, Home::Module(module));
    let id = all_mut(&mut s, track(2)).context("no place")?.add(m)?;
    assign(
        &mut s,
        track(2),
        id,
        0,
        &Auto::Hosted { module, id: 7 },
        0.3,
    )?;
    let still = render(&s)?;
    routing::check(&s)?;
    let mut plain = s.clone();
    plain.tracks[2].lane.modulation = Default::default();
    assert!(render(&plain)? != still, "nothing moves");
    for seed in 0..2 {
        assert!(assert_same(&s, seed, 16_000, 1)?);
    }
    let play = |threads: usize| -> Result<Vec<u32>> {
        FORCED.set(threads);
        let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let mut all = vec![];
        for _ in 0..40 {
            all.extend(out.play(512, Instant::now()).iter().map(|x| x.to_bits()));
        }
        p.stop()?;
        FORCED.set(0);
        Ok(all)
    };
    let one = play(1)?;
    assert!(one.iter().any(|x| f32::from_bits(*x).abs() > 0.01));
    for threads in [2, 4, 8] {
        assert!(play(threads)? == one, "{threads} threads");
    }
    // What plays is what an export writes, within what a device takes.
    let one: Vec<f32> = one.into_iter().map(f32::from_bits).collect();
    let still = left(&still).into_iter().map(|x| x.clamp(-1., 1.));
    close(&one, &still.take(one.len()).collect::<Vec<_>>(), 1e-6);
    Ok(())
}

#[test]
fn mono_and_widening_effects_work() -> Result<()> {
    let _dir = setup();
    for (name, levels) in [("mono", [2., 2.]), ("wide", [1., -1.])] {
        let mut s = song(1, 3000)?;
        let plain = render(&s)?;
        put(&mut s, track(0), &studio(name))?;
        for (x, y) in render(&s)?.chunks(2).zip(plain.chunks(2)) {
            let middle = (y[0] + y[1]) / 2.;
            let far = (x[0] - middle * levels[0]).abs() + (x[1] - middle * levels[1]).abs();
            assert!(far < 1e-6, "{name}: {x:?} from {y:?}");
        }
    }
    Ok(())
}

#[test]
fn note_effects_play_in_front_of_instruments() -> Result<()> {
    let _dir = setup();
    let octave = studio("octave");
    assert!(octave.plays_notes());
    let mut s = song(0, 0)?;
    s.tracks.push(notes(&[(240, 40, 240, 127)])?);
    // Nobody there who could play the notes.
    let seat = put(&mut s, track(0), &octave)?;
    assert_eq!(seat.spot, Spot::Player(0));
    let error = format!("{:#}", Graph::new(&s, 0, false).err().unwrap());
    assert!(error.contains("Note effects need"), "{error}");
    put(&mut s, track(0), &studio("midi"))?;
    let start = 240 * 96_000 / session::BAR as usize;
    let heard = render(&s)?;
    let key = |pcm: &[f32], at: usize| right(pcm)[at] / 4. * 128.;
    assert_eq!([key(&heard, start - 1), key(&heard, start)], [0., 52.]);
    assert_eq!(key(&heard, start * 2), 0.);
    // Its controller gets through on the same frame, with the velocity.
    assert_eq!([left(&heard)[start - 1], left(&heard)[start]], [0., 1.]);
    // Two in a row, and one that is switched off.
    let second = put(&mut s, track(0), &octave)?;
    set(&mut s, second, 0, 7.);
    assert_eq!(key(&render(&s)?, start), 59.);
    s.tracks[0].lane.players[0].on = false;
    assert_eq!(key(&render(&s)?, start), 47.);
    Ok(())
}

#[test]
fn controllers_reach_an_instrument_on_their_frame() -> Result<()> {
    let _dir = setup();
    let mut s = song(0, 0)?;
    s.tracks.push(notes(&[(0, 64, 1920, 100)])?);
    put(&mut s, track(0), &studio("midi"))?;
    let p = s.tracks[0].lane.plugin.as_mut().unwrap();
    p.controls = vec![(1, 127), (129, 64), (128, 0), (130, 0)];
    assert!(p.valid());
    let near = |x: f32, y: f32| assert!((x - y).abs() < 1e-3, "{x} and {y}");
    let rest = render(&s)?;
    near(left(&rest)[0], 1.);
    near(right(&rest)[0], 2. + 0.0078);
    assert!(automation::list(&s, track(0)).contains(&Auto::Control(129)));
    let store = |s: &mut Session, cc: u8, list: &[(u64, f32, Shape)]| {
        let points = list.iter().map(|&(at, v, shape)| Point::new(at, v, shape));
        automation::store(s, track(0), &Auto::Control(cc), points.collect())
    };
    store(&mut s, 1, &[(0, 0., Shape::Hold), (1000, 0.5, Shape::Hold)])?;
    store(
        &mut s,
        129,
        &[(0, 0.5, Shape::Linear), (64_000, 1., Shape::Linear)],
    )?;
    store(
        &mut s,
        128,
        &[(0, 0., Shape::Hold), (3200, 1., Shape::Hold)],
    )?;
    store(
        &mut s,
        130,
        &[(0, 0., Shape::Hold), (6400, 1., Shape::Hold)],
    )?;
    let pcm = render(&s)?;
    let (l, r) = (left(&pcm), right(&pcm));
    near(l[900], 0.);
    near(l[999], 0.);
    near(l[1000], 64. / 127.);
    near(l[3199], 64. / 127.);
    near(l[3200], 64. / 127. + 2.);
    near(l[6400], 64. / 127. + 2. + 4. * 127. / 128.);
    for at in [0, 16_000, 32_000, 63_000] {
        near(r[at] - 2., at as f32 / 64_000.);
    }
    Ok(())
}

#[test]
fn thousands_of_parameters_are_listed_moved_and_kept() -> Result<()> {
    let _dir = setup();
    let many = studio("many");
    assert_eq!(many.params().len(), 2000);
    let p = &many.params()[0];
    assert!(p.bypass && p.steps == 1 && many.own_bypass() == Some(p));
    assert_eq!(
        (many.params()[10].steps, many.params()[1234].group.as_str()),
        (4, "Bank 12")
    );
    let mut s = song(1, 4000)?;
    let plain = render(&s)?;
    let seat = put(&mut s, track(0), &many)?;
    let Spot::Module(module) = seat.spot else {
        panic!("an effect belongs into the rack");
    };
    let param = Auto::Hosted { module, id: 2999 };
    assert!(automation::list(&s, track(0)).contains(&param));
    let info = automation::info(&s, track(0), &param).unwrap();
    assert_eq!(info.label(), "Many Bank 19 • Knob 1999");
    automation::write(&mut s, track(0), &param, 0.5)?;
    assert_eq!(automation::read(&s, track(0), &param), Some(0.5));
    let louder: Vec<f32> = plain.iter().map(|x| x * 1.5).collect();
    close(&louder, &render(&s)?, 1e-6);
    let curve = vec![
        Point::new(0, 0., Shape::Hold),
        Point::new(1777, 1., Shape::Hold),
    ];
    automation::store(&mut s, track(0), &param, curve)?;
    let dir = tempfile::tempdir()?;
    s.save(&dir.path().join("many.tcs"), false)?;
    let s = Session::open(&dir.path().join("many.tcs"))?;
    for (i, (x, y)) in render(&s)?.iter().zip(&plain).enumerate() {
        let by = if i / 2 < 1777 { 1. } else { 2. };
        assert!((x - y * by).abs() < 1e-6, "sample {i}");
    }
    Ok(())
}

#[test]
fn large_states_travel_with_the_project() -> Result<()> {
    let _dir = setup();
    let mut big = studio("big");
    big.set(1000, 77.)?;
    let big = big.refresh()?;
    let size = big.state().bytes()?.len();
    assert!(size > 3 << 20, "{size}");
    let mut s = song(1, 1000)?;
    let seat = put(&mut s, track(0), &big)?;
    put(&mut s, track(0), &big)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("big.tcs");
    s.save(&path, false)?;
    // Both have the same state, which is stored once and as it is.
    let grown = fs::metadata(&path)?.len() as usize;
    assert!(grown > size && grown < size + (1 << 20), "{grown}");
    let again = Session::open(&path)?;
    let p = again.plugin(seat).unwrap();
    assert_eq!(p.state(), big.state());
    // The plug-in checks every byte of it.
    Host::open(p)?.process(&mut [0.; 4])?;
    render(&again)?;
    let mut cut = fs::read(&path)?;
    cut.truncate(cut.len() - 1);
    fs::write(&path, cut)?;
    assert!(Session::open(&path).is_err());
    Ok(())
}

#[test]
fn tails_ring_out_behind_the_song() -> Result<()> {
    let _dir = setup();
    let ring = studio("ring");
    assert_eq!((ring.has().tail, ring.rings(Rate::FILE)), (24_000, 24_000));
    let mut s = song(1, 5000)?;
    let seat = put(&mut s, track(0), &ring)?;
    let whole = render(&s)?;
    assert_eq!(whole.len(), (5000 + 24_000) * 2);
    assert_eq!([whole[5000 * 2], whole[28_998 * 2]], [0.25, 0.25]);
    // Exports hold all of it, and every stem has the same length.
    let dir = tempfile::tempdir()?;
    let wav = dir.path().join("mix.wav");
    crate::audio::export(&s, &wav)?;
    assert_eq!(hound::WavReader::open(&wav)?.duration(), 29_000);
    crate::audio::export(&s, &dir.path().join("mix.stems"))?;
    let stem = fs::read_dir(dir.path().join("mix.stems"))?
        .next()
        .unwrap()?;
    assert_eq!(hound::WavReader::open(stem.path())?.duration(), 29_000);
    // Bounded by the setting, and off in projects from before it.
    s.plugin_mut(seat).unwrap().ring = 0;
    assert_eq!(render(&s)?.len(), 5000 * 2);
    let p = s.plugin_mut(seat).unwrap();
    p.ring = 1;
    p.set(1000, 480_000.)?;
    let long = p.refresh()?;
    assert_eq!(long.rings(Rate::FILE), 48_000);
    // One that is switched off asks for nothing.
    *s.plugin_mut(seat).unwrap() = long;
    assert_eq!(render(&s)?.len(), 53_000 * 2);
    s.tracks[0].lane.sound.modules[0].on = false;
    assert_eq!(render(&s)?.len(), 5000 * 2);
    Ok(())
}

#[test]
fn plugins_know_where_the_song_is() -> Result<()> {
    let _dir = setup();
    let mut s = song(1, 250_000)?;
    s.timing(session::Marker {
        frame: 96_000,
        bpm: 90.into(),
        meter: 3,
    })?;
    let seat = put(&mut s, track(0), &studio("place"))?;
    let mut ask = |what: f64, cycle: Option<(u64, u64)>, at: u64| -> Result<f32> {
        set(&mut s, seat, 0, what);
        s.cycle = cycle;
        let mut g = Graph::new(&s, at, cycle.is_some())?;
        let mut out = [[0.; 2]; BLOCK];
        g.block(&mut out)?;
        Ok(out[0][0] * 1000.)
    };
    let near = |x: f32, y: f32| assert!((x - y).abs() < 1e-2, "{x} and {y}");
    near(ask(0., None, 0)?, 120.);
    near(ask(0., None, 100_000)?, 90.);
    near(ask(1., None, 100_000)?, 3.);
    near(ask(2., None, 48_000)?, 2.);
    // A bar and a beat behind the change of tempo.
    near(ask(2., None, 96_000 + 32_000 * 4)?, 8.);
    near(ask(3., None, 96_000 + 32_000 * 4)?, 7.);
    near(ask(4., None, 96_000 + 32_000 * 4)?, 2.);
    near(ask(5., None, 0)?, 1.);
    near(ask(6., None, 0)?, 0.);
    near(ask(6., Some((24_000, 72_000)), 24_000)?, 1.);
    near(ask(7., Some((24_000, 72_000)), 24_000)?, 1.);
    near(ask(8., Some((24_000, 72_000)), 24_000)?, 3.);
    near(ask(9., None, 48_000)?, 1.);
    Ok(())
}

#[test]
fn projects_from_before_open_and_sound_the_same() -> Result<()> {
    let _dir = setup();
    // An insert as earlier builds stored it, behind a sound device.
    let mut s = song(1, 4000)?;
    let late = studio("late");
    let text = serde_json::json!({
        "path": late.path(), "id": late.id(), "label": "Late",
        "params": [{"id": 1000, "name": "Delay", "min": 0., "max": 4096., "steps": 4096,
            "base": 100., "value": 200.}],
        "state": state::encode(late.state().bytes()?),
    });
    let old: Plugin = serde_json::from_value(text)?;
    s.tracks[0].lane.plugin = Some(old.clone());
    s.tracks[0].lane.sound = Patch::preset(0);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("old.tcs");
    s.save(&path, false)?;
    let bytes = fs::read(&path)?;
    for word in ["uid", "hosted", "players", "feed", "states", "\"ring\""] {
        let found = bytes.windows(word.len()).any(|w| w == word.as_bytes());
        assert!(!found, "{word} would keep earlier builds from opening this");
    }
    let open = Session::open(&path)?;
    assert_eq!(open.tracks[0].lane.sound, s.tracks[0].lane.sound);
    let p = open.tracks[0].lane.plugin.as_ref().unwrap();
    assert_eq!(
        (p.params(), p.state(), p.rings(Rate::FILE)),
        (old.params(), old.state(), 0)
    );
    let mix = render(&open)?;
    close(&render(&s)?, &mix, 0.);
    // The delay is made up for, so only the devices are heard.
    let mut plain = s.clone();
    plain.tracks[0].lane.plugin = None;
    close(&render(&plain)?, &mix, 1e-6);
    // Damage to one state does not take the project with it.
    let mut broken = old.clone();
    broken.state = serde_json::from_str("\"no base64\"")?;
    s.tracks[0].lane.plugin = Some(broken);
    s.save(&path, true)?;
    let open = Session::open(&path)?;
    assert!(Graph::new(&open, 0, false).is_err());
    Ok(())
}

#[test]
fn copies_are_instances_of_their_own() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 1000)?;
    let seat = put(&mut s, track(0), &studio("wide"))?;
    let id = s.plugin(seat).unwrap().uid();
    assert_ne!(id, 0);
    s.duplicate_rows(&[0], None)?;
    s.settle_plugins();
    let all: Vec<u64> = s.seats().iter().map(|x| x.2.uid()).collect();
    assert_eq!(all.len(), 2);
    assert!(all[0] == id && all[1] != id && s.seat_of(id) == Some(seat));
    // In a split, and through a preset of the whole sound.
    let kept = Patch::from_json(&s.tracks[0].lane.sound.to_json()?)?;
    s.tracks[2].lane.sound.append(&kept)?;
    s.settle_plugins();
    let mut all: Vec<u64> = s.seats().iter().map(|x| x.2.uid()).collect();
    all.dedup();
    assert_eq!(all.len(), 3);
    let _ = Routing::ALL;
    Ok(())
}

/// 64 MiB from the plug-in into the project, through its file and back, with
/// every byte looked at on the way in.
#[test]
fn a_state_of_64_mebibytes_is_no_different() -> Result<()> {
    let dir = setup();
    let file = super::tests::compile_with(
        dir.path(),
        "studio_clap.c",
        "Huge.clap",
        "-DBIG_STATE=(64u<<20)",
    );
    let mut huge = Plugin::inspect(&file, Some("org.trackcraft.studio.big"), true)?.remove(0);
    huge.set(1000, 5.)?;
    let huge = huge.refresh()?;
    assert!(huge.state().bytes()?.len() > 64 << 20);
    let mut s = song(1, 1000)?;
    let seat = put(&mut s, track(0), &huge)?;
    let path = dir.path().join("huge.tcs");
    s.save(&path, false)?;
    let open = Session::open(&path)?;
    assert_eq!(open.plugin(seat).unwrap().state(), huge.state());
    // An instance that plays takes it, and hands it back.
    let i = live::Instance::start(open.plugin(seat).unwrap(), Wanted::default());
    assert!(
        i.ready(Instant::now() + Duration::from_secs(60)),
        "{:?}",
        i.status()
    );
    i.set(1000, 6.);
    i.order(live::Job::Save);
    let end = Instant::now() + Duration::from_secs(60);
    let saved = loop {
        let mut all = i.listen().into_iter();
        if let Some(live::Word::Saved(params, state)) =
            all.find(|w| matches!(w, live::Word::Saved(..)))
        {
            break (params, state);
        }
        assert!(Instant::now() < end, "{:?}", i.status());
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(saved.0[0].value, 6.);
    assert_eq!(saved.1.bytes()?.len(), huge.state().bytes()?.len());
    i.order(live::Job::Load(huge.state().clone(), vec![]));
    i.order(live::Job::Params);
    let end = Instant::now() + Duration::from_secs(60);
    while !i
        .listen()
        .iter()
        .any(|w| matches!(w, live::Word::Params(p) if p[0].value == 5.))
    {
        assert!(Instant::now() < end, "{:?}", i.status());
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Copied tracks listen to and carry each other's copies, and lose what is not
/// there in another project.
#[test]
fn connections_go_along_with_copied_tracks() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 1000)?;
    let seat = put(&mut s, track(1), &studio("listen"))?;
    let key = routing::track_key(&mut s, 0)?;
    s.plugin_mut(seat).unwrap().key = Some(Tap {
        key,
        pre: true,
        first: false,
    });
    s.tracks.push(notes(&[(0, 60, 10, 1)])?);
    put(&mut s, track(2), &studio("multi"))?;
    s.spread_outputs(2)?;
    let heard = |s: &Session, i: usize| s.tracks[i].lane.hosted()[0].2.key.map(|t| t.key);
    let id = |s: &Session, i: usize| Key::Track(s.tracks[i].lane.routing.id);
    let count = s.tracks.len();
    let all: Vec<usize> = (0..count).collect();
    s.duplicate_rows(&all, None)?;
    s.settle_plugins();
    assert_eq!(heard(&s, 1), Some(id(&s, 0)));
    assert_eq!(heard(&s, count + 1), Some(id(&s, count)));
    assert_ne!(id(&s, 0), id(&s, count));
    assert_eq!(s.feeder(count + 4), Some((count + 2, 1)));
    // Alone, a copy goes on with the original.
    s.duplicate_rows(&[1], None)?;
    assert_eq!(heard(&s, 2), Some(id(&s, 0)));
    let mut numbers: Vec<u64> = vec![];
    s.settle_plugins();
    numbers.extend(s.seats().iter().map(|x| x.2.uid()));
    let whole = numbers.len();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), whole);
    // Nobody takes the number of a track that a plug-in still listens to.
    let lost = id(&s, 0);
    s.tracks.remove(0);
    assert_ne!(routing::track_key(&mut s, 3)?, lost);
    Ok(())
}
