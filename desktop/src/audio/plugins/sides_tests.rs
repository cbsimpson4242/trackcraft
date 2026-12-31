// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins with several side inputs, each of which hears something else. The
//! synthetic ones add up what they hear, each input at a weight that goes by
//! its name: Duck once, Voice, which has one channel, twice, and Key four times.
use super::{
    latency_tests::{bend, tones},
    live::{self, Status},
    live_tests::{hear, left, plugin, LONG},
    studio_tests::{close, notes, put, set, song, studio, track},
    tests::{compile, setup},
    *,
};
use crate::{
    audio::{
        automation::Owner, pool::FORCED, routing, tests::render, Graph,
        Playback, BLOCK, RATE,
    },
    session::{hosted::Seat, Session},
};

/// The same plug-in in both formats.
fn both(dir: &Path, name: &str) -> Result<[Plugin; 2]> {
    let file = compile(dir, "studio_vst3.c", "Studio.vst3");
    let mut all = Plugin::approve_all(&file)?;
    let at = all.iter().position(|p| p.name().eq_ignore_ascii_case(name));
    let vst3 = all.remove(at.context("not in there")?);
    let clap = studio(&name.to_lowercase());
    // The numbers of their settings are those of each format.
    Ok([clap, vst3])
}
/// Sets one of the settings by its name, as far along its way as told.
fn turn(s: &mut Session, seat: Seat, name: &str, part: f64) -> Result<()> {
    let p = s.plugin_mut(seat).context("gone")?;
    let found = p.params().iter().find(|p| p.name == name);
    let (id, value) = found
        .map(|p| (p.id, p.min + (p.max - p.min) * part))
        .context("no such setting")?;
    p.set(id, value)
}
fn names(p: &Plugin) -> Vec<(String, u8)> {
    let all = p.sides().into_iter();
    all.map(|b| (b.name, b.channels)).collect()
}
fn listen(s: &mut Session, seat: Seat, at: usize, from: Owner, pre: bool) -> Result<()> {
    let key = match from {
        Owner::Bus(id) => routing::Key::Bus(id),
        Owner::Track(i) => routing::track_key(s, i)?,
        _ => anyhow::bail!("nothing to hear"),
    };
    let tap = Tap { key, pre, first: false };
    s.plugin_mut(seat).context("gone")?.listen_to(at, Some(tap));
    Ok(())
}
/// Each track of a song alone, as if nothing else was there.
fn alone(s: &Session, i: usize) -> Result<Vec<f32>> {
    let mut one = s.clone();
    one.tracks = vec![s.tracks[i].clone()];
    one.tracks[0].lane.sound = Default::default();
    one.tracks[0].lane.routing = Default::default();
    one.routing = Default::default();
    render(&one)
}
/// Both channels of a signal added up at half their level, as an input of one
/// channel hears them.
fn mono(pcm: &[f32]) -> Vec<f32> {
    let one = |f: &[f32]| [(f[0] + f[1]) / 2.; 2];
    pcm.chunks_exact(2).flat_map(one).collect()
}
fn sum(parts: &[(&[f32], f32)]) -> Vec<f32> {
    let len = parts.iter().map(|p| p.0.len()).min().unwrap_or(0);
    let one = |i: usize| parts.iter().map(|(p, by)| p[i] * by).sum();
    (0..len).map(one).collect()
}

#[test]
fn every_side_input_hears_its_own_source_in_both_formats_and_places() -> Result<()> {
    let dir = setup();
    for (n, plugin) in both(dir.path(), "Sides")?.into_iter().enumerate() {
        let all = [("Duck", 2), ("Voice", 1), ("Key", 2)];
        let all = all.map(|(n, c)| (n.to_string(), c));
        assert_eq!(names(&plugin), all, "format {n}");
        for apart in [Apart::Own, Apart::Inside] {
            Rules::set_all(apart)?;
            let mut s = song(4, 6000)?;
            let parts: Vec<_> = (0..4).map(|i| alone(&s, i)).collect::<Result<_>>()?;
            s.tracks[1].lane.volume = 0.5;
            let bus = s.routing.add("Group")?;
            s.tracks[3].lane.routing.output = routing::Output::Bus(bus);
            s.routing.buses[0].output = routing::Output::Off;
            for i in [1, 2] {
                s.tracks[i].lane.routing.output = routing::Output::Off;
            }
            let seat = put(&mut s, track(0), &plugin)?;
            let what = format!("format {n}, {apart:?}");
            close(&parts[0], &render(&s)?, 0.);
            // One after the other, and the middle one in between.
            listen(&mut s, seat, 0, track(1), false)?;
            listen(&mut s, seat, 2, Owner::Bus(bus), false)?;
            routing::check(&s)?;
            let two = [(&parts[0][..], 1.), (&parts[1], 0.5), (&parts[3], 4.)];
            close(&sum(&two), &render(&s)?, 1e-5);
            listen(&mut s, seat, 1, track(2), false)?;
            let voice = mono(&parts[2]);
            let mut three = two.to_vec();
            three.push((&voice, 2.));
            close(&sum(&three), &render(&s)?, 1e-5);
            // Two inputs may hear the same, ahead of the fader and behind it.
            listen(&mut s, seat, 2, track(1), true)?;
            let same = [(&parts[0][..], 1.), (&parts[1], 4.5), (&voice, 2.)];
            close(&sum(&same), &render(&s)?, 1e-5);
            // What it feeds cannot be heard by any of its inputs.
            s.tracks[0].lane.routing.output = routing::Output::Bus(bus);
            let mut ring = s.clone();
            listen(&mut ring, seat, 1, Owner::Bus(bus), false)?;
            assert!(routing::check(&ring).is_err(), "{what}");
            // Saved and opened again, all of them are there.
            let word = serde_json::to_string(s.plugin(seat).context("gone")?)?;
            let again: Plugin = serde_json::from_str(&word)?;
            assert_eq!(again.taps().count(), 3, "{what}");
            let two: Vec<_> = s.routing.buses.iter().map(|b| b.id).collect();
            listen(&mut s, seat, 1, track(3), false)?;
            s.tracks[0].lane.routing.output = routing::Output::Master;
            listen(&mut s, seat, 2, Owner::Bus(two[0]), false)?;
            routing::remove_bus(&mut s, two[0])?;
            assert_eq!(s.plugin(seat).context("gone")?.taps().count(), 2);
        }
    }
    Ok(())
}

/// A song with several of them, which hear each other's tracks.
fn crowd(dir: &Path) -> Result<Session> {
    let mut s = song(4, 30_000)?;
    let bus = s.routing.add("Group")?;
    s.tracks[3].lane.routing.output = routing::Output::Bus(bus);
    let [clap, vst3] = both(dir, "Sides")?;
    let first = put(&mut s, track(0), &clap)?;
    listen(&mut s, first, 0, track(1), true)?;
    listen(&mut s, first, 1, track(2), false)?;
    let late = put(&mut s, track(1), &studio("late"))?;
    set(&mut s, late, 0, 777.);
    let second = put(&mut s, track(1), &vst3)?;
    listen(&mut s, second, 0, track(2), true)?;
    listen(&mut s, second, 2, track(3), false)?;
    let third = put(&mut s, Owner::Bus(bus), &vst3)?;
    listen(&mut s, third, 1, track(2), false)?;
    s.tracks.push(notes(&[(0, 60, 480, 100), (700, 60, 300, 80)])?);
    let own = put(&mut s, track(4), &both(dir, "Speak")?[0])?;
    listen(&mut s, own, 0, track(0), false)?;
    listen(&mut s, own, 1, Owner::Bus(bus), true)?;
    s.plugin_mut(late).context("gone")?.renew();
    let p = s.plugin(late).context("gone")?.refresh()?;
    *s.plugin_mut(late).context("gone")? = p;
    s.settle_plugins();
    routing::check(&s)?;
    Ok(s)
}

#[test]
fn many_side_inputs_sound_the_same_on_any_number_of_threads_and_exported() -> Result<()> {
    let dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let s = crowd(dir.path())?;
        let whole = render(&s)?;
        assert!(whole.iter().any(|x| x.abs() > 0.1));
        for threads in [1, 2, 3, 4, 8] {
            FORCED.set(threads);
            let all = render(&s);
            FORCED.set(0);
            assert!(all? == whole, "{apart:?} on {threads}");
        }
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        for (_, _, p) in s.seats() {
            let i = live::find(p.uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
            i.hurry(2000);
        }
        let live = hear(&mut out, 40);
        let want = left(&whole).into_iter().map(|x| x.clamp(-1., 1.));
        let want: Vec<f32> = want.take(live.len()).collect();
        assert!(live == want, "{apart:?}: live");
    }
    Ok(())
}

/// An instrument plays ahead of the sound of its track, so it hears the block
/// before. It has no main input here, and all of its inputs have a source.
#[test]
fn an_instrument_hears_the_block_before() -> Result<()> {
    let dir = setup();
    for plugin in both(dir.path(), "Speak")? {
        assert!(plugin.instrument());
        let there = [("Carrier".to_string(), 2), ("Breath".to_string(), 1)];
        assert_eq!(names(&plugin), there);
        for apart in [Apart::Own, Apart::Inside] {
            Rules::set_all(apart)?;
            let mut s = song(2, 9000)?;
            let parts = [alone(&s, 0)?, alone(&s, 1)?];
            for t in &mut s.tracks {
                t.lane.routing.output = routing::Output::Off;
            }
            s.tracks.push(notes(&[(0, 60, 1, 1)])?);
            let seat = put(&mut s, track(2), &plugin)?;
            let quiet = render(&s)?;
            assert!(quiet[4000..].iter().all(|x| *x == 0.));
            listen(&mut s, seat, 0, track(0), false)?;
            listen(&mut s, seat, 1, track(1), false)?;
            routing::check(&s)?;
            let voice = mono(&parts[1]);
            let want = sum(&[(&parts[0], 1.), (&voice, 2.)]);
            let all = render(&s)?;
            let from = 4000;
            let n = 12_000 - from;
            close(&want[from - BLOCK * 2..][..n], &all[from..][..n], 1e-5);
            // Nobody has to wait for it, so it may hear what hears it.
            let back = put(&mut s, track(0), &studio("listen"))?;
            listen(&mut s, back, 0, track(2), false)?;
            routing::check(&s)?;
            render(&s)?;
        }
    }
    Ok(())
}

/// One input of a plug-in is heard by itself, wherever the plug-in stands.
#[test]
fn a_side_input_is_heard_in_the_place_of_its_plugin() -> Result<()> {
    use crate::audio::sound::overheard::{Keyhole, INSTRUMENT};
    let dir = setup();
    Rules::set_all(Apart::Inside)?;
    for (name, back) in [("Sides", 0), ("Speak", BLOCK * 2)] {
        for plugin in both(dir.path(), name)? {
            let mut s = song(3, 9000)?;
            let voice = alone(&s, 1)?;
            for i in [1, 2] {
                s.tracks[i].lane.routing.output = routing::Output::Off;
            }
            let on = match plugin.instrument() {
                true => {
                    // The audio of its track is not what is listened to.
                    let audio = s.tracks[0].clone();
                    let keys = notes(&[(0, 60, 1, 1)])?;
                    s.tracks.push(crate::audio::mixed_tests::joined(keys, audio)?);
                    s.tracks[0].lane.routing.output = routing::Output::Off;
                    3
                }
                false => 0,
            };
            let seat = put(&mut s, track(on), &plugin)?;
            listen(&mut s, seat, 0, track(2), false)?;
            listen(&mut s, seat, 1, track(1), false)?;
            let id = match seat.spot {
                crate::session::hosted::Spot::Module(id) => id,
                _ => INSTRUMENT,
            };
            let hole = Arc::new(Keyhole::new(1));
            hole.hear(true);
            let mut g = Graph::new(&s, 0, true)?;
            g.look(&vec![(routing::Place::Track(on), seat.way, id, hole.clone())]);
            let mut all = vec![];
            let mut block = [[0.; 2]; BLOCK];
            for _ in 0..30 {
                g.block(&mut block)?;
                all.extend_from_slice(block.as_flattened());
            }
            let from = 2_000;
            let want = &voice[from - back..][..all.len() - from];
            close(want, &all[from..], 1e-5);
            assert!(hole.peak() > 0.01);
        }
    }
    Ok(())
}

/// The inputs come and go while the song plays. The plug-in is off for that,
/// which is not to be heard as a click, and the sources find their inputs.
#[test]
fn side_inputs_that_come_later_or_change_places_do_not_click() -> Result<()> {
    let dir = setup();
    for one in both(dir.path(), "Sides")? {
        for apart in [Apart::Own, Apart::Inside] {
            Rules::set_all(apart)?;
            let (mut s, _) = tones()?;
            s.tracks[1].lane.routing.output = routing::Output::Off;
            s.tracks[2].lane.routing.output = routing::Output::Off;
            let seat = put(&mut s, track(0), &one)?;
            turn(&mut s, seat, "Order", 1.)?;
            // It says what it has when it is opened with that setting.
            let p = s.plugin(seat).context("gone")?.refresh()?.refresh()?;
            *s.plugin_mut(seat).context("gone")? = p;
            s.settle_plugins();
            assert!(!plugin(&s, seat).has().side && names(plugin(&s, seat)).is_empty());
            let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
            i.hurry(2000);
            let mut all = hear(&mut out, 20);
            for (part, count) in [(0., 3), (0.5, 3), (1., 0), (0., 3)] {
                turn(&mut s, seat, "Order", part)?;
                i.follow(plugin(&s, seat));
                let first = if part == 0.5 { "Key" } else { "Duck" };
                let end = Instant::now() + LONG;
                let come = |i: &live::Instance| {
                    let sides = i.has().sides;
                    sides.len() == count && sides.first().is_none_or(|b| b.name == first)
                };
                while !come(&i) {
                    all.extend(hear(&mut out, 1));
                    assert_eq!(i.status(), Status::Running);
                    assert!(Instant::now() < end, "{part} never came");
                    thread::sleep(Duration::from_millis(3));
                }
                s.plugin_mut(seat).context("gone")?.note(i.has());
                if count > 0 && plugin(&s, seat).taps().count() == 0 {
                    listen(&mut s, seat, 1, track(1), false)?;
                }
                assert!(play.replace_graph(&s, false)?);
                out.settle();
                all.extend(hear(&mut out, 40));
                let voices = plugin(&s, seat).ears().map(|t| t.0).collect::<Vec<_>>();
                assert_eq!(voices.len(), count.min(1), "{part}");
            }
            // The other way round and back again, Voice is in the middle.
            let (sharp, at) = bend(&all);
            assert!(sharp < 0.004, "{apart:?}: a step of {sharp} at {at}");
            // In the end it is as if all of it had been there from the start.
            drop((play, out));
            let want = left(&render(&s)?);
            let end = all.len() - 8000..all.len();
            close(&want[end.clone()], &all[end], 1e-5);
        }
    }
    Ok(())
}

/// The most inputs there can be, without memory being taken for a block.
#[test]
fn side_inputs_take_no_memory_while_they_play() -> Result<()> {
    let dir = setup();
    Rules::set_all(Apart::Inside)?;
    let s = crowd(dir.path())?;
    let tenant = live::fresh();
    let _held = crate::audio::hosted::load(&s);
    let stage = live::Stage::enter(tenant);
    let mut g = Graph::new(&s, 0, false)?;
    drop(stage);
    for (_, _, p) in s.seats() {
        let i = live::find(p.uid()).context("not running")?;
        assert!(i.ready(Instant::now() + LONG));
    }
    let mut out = [[0f32; 2]; BLOCK];
    for _ in 0..20 {
        g.block(&mut out)?;
    }
    let mut loud = false;
    let count = crate::audio::device_tests::allocations(|| {
        for _ in 0..80 {
            g.block(&mut out).unwrap();
            loud |= out.iter().any(|x| x[0].abs() > 0.01);
        }
    });
    assert!(loud);
    assert_eq!(count, 0);
    Ok(())
}
