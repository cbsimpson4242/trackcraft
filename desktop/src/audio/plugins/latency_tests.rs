// SPDX-License-Identifier: GPL-3.0-or-later
//! A plug-in that needs more or less time than before, while the song plays:
//! nothing clicks, and every track is in step again afterwards, to the frame.
use super::{
    guest_tests::{guest, guest_vst3, play_until, running},
    helper::{self, Effect, Player},
    live::{self, Job, Status, Word},
    live_tests::{hear, left, plugin, LONG},
    offers::Tell,
    studio_tests::{close, put, set, song, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{
        automation::{self, Owner, Param, Point, Shape},
        routing,
        tests::render,
        Graph, Playback, BLOCK, RATE,
    },
    session::{self, hosted::Seat, Session},
};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

/// Tracks with a tone each, the second of them through a bus.
pub(super) fn tones() -> Result<(Session, u16)> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    for (i, hz) in [110., 165., 220.].into_iter().enumerate() {
        let new = session::create(format!("Tone {i}"), |w| {
            for n in 0..600_000 {
                let x = (n as f64 * hz * std::f64::consts::TAU / RATE as f64).sin();
                w.write_sample(x as f32 * 0.2)?;
                w.write_sample(x as f32 * 0.2)?;
            }
            Ok(())
        })?;
        s.tracks.push(new);
    }
    let bus = s.routing.add("Late")?;
    s.tracks[1].lane.routing.output = routing::Output::Bus(bus);
    Ok((s, bus))
}
/// The sharpest bend of a signal, and where it is. A step of any size has one
/// at least that large.
pub(super) fn bend(x: &[f32]) -> (f32, usize) {
    let all = x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs());
    let sharper = |a: (f32, usize), b: (f32, usize)| if b.0 > a.0 { b } else { a };
    all.zip(1..).fold((0., 0), sharper)
}

/// Plays while the two late plug-ins change what they need, one after the
/// other. Returns all of it, and where each change was over.
fn turned(s: &mut Session, late: &[(Seat, u32)]) -> Result<(Vec<f32>, Vec<usize>)> {
    let (play, mut out) = Playback::simulated(s, 0, false, RATE)?;
    // What is heard is not to depend on how busy the computer is.
    for (seat, _) in late {
        let i = live::find(plugin(s, *seat).uid()).context("not running")?;
        assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
        i.hurry(2000);
    }
    let mut all = hear(&mut out, 20);
    let mut done = vec![];
    for &(seat, frames) in late {
        let i = live::find(plugin(s, seat).uid()).context("not running")?;
        set(s, seat, 0, frames.into());
        i.follow(plugin(s, seat));
        let end = Instant::now() + LONG;
        while i.latency() != frames {
            all.extend(hear(&mut out, 1));
            assert_eq!(i.status(), Status::Running, "{frames}");
            assert!(Instant::now() < end, "{frames} never came");
            thread::sleep(Duration::from_millis(5));
        }
        s.plugin_mut(seat).unwrap().note(i.has());
        let heard = all.len();
        let on = play.replace_graph(s, false)?;
        assert!(on, "{frames} at {heard}, over: {}", play.done());
        out.settle();
        all.extend(hear(&mut out, 32));
        done.push(all.len());
        all.extend(hear(&mut out, 10));
    }
    Ok((all, done))
}

#[test]
fn another_latency_neither_clicks_nor_puts_anything_out_of_step() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let (mut s, bus) = tones()?;
        let plain = left(&render(&s)?);
        s.tracks[0].lane.mute = true;
        s.tracks[1].lane.mute = true;
        let alone = left(&render(&s)?);
        s.tracks[0].lane.mute = false;
        s.tracks[1].lane.mute = false;
        let own = put(&mut s, track(0), &studio("late"))?;
        let shared = put(&mut s, Owner::Bus(bus), &studio("late"))?;
        let turns = [
            (own, 3000),
            (shared, 2000),
            (own, 50),
            (shared, 0),
            (shared, 4000),
        ];
        let (all, done) = turned(&mut s, &turns)?;
        let (sharp, at) = bend(&all);
        assert!(sharp < 0.002, "{apart:?}: a step of {sharp} at {at}");
        for at in done {
            close(&plain[at..at + 5120], &all[at..at + 5120], 1e-5);
        }
        // What has nothing to do with it goes on as if nothing was.
        for (seat, frames) in [(own, 100), (shared, 100)] {
            set(&mut s, seat, 0, frames.into());
            s.plugin_mut(seat).unwrap().renew();
        }
        s.settle_plugins();
        s.tracks[0].lane.volume = 1e-12;
        s.tracks[1].lane.volume = 1e-12;
        let (all, _) = turned(&mut s, &turns)?;
        close(&alone[..all.len()], &all, 1e-6);
    }
    Ok(())
}

/// The same around a plug-in that listens to another track, which waits for it.
#[test]
fn listeners_stay_in_step_with_a_key_that_gets_later() -> Result<()> {
    let _dir = setup();
    let (mut s, bus) = tones()?;
    let own = put(&mut s, track(2), &studio("late"))?;
    let shared = put(&mut s, Owner::Bus(bus), &studio("late"))?;
    let listens = put(&mut s, track(0), &studio("listen"))?;
    let key = routing::track_key(&mut s, 2)?;
    s.plugin_mut(listens).unwrap().key = Some(Tap { key, pre: true, first: false });
    routing::check(&s)?;
    let turns = [(own, 3000), (shared, 1000), (own, 0)];
    let want = left(&render(&s)?);
    let (all, done) = turned(&mut s, &turns)?;
    for at in done {
        close(&want[at..at + 5120], &all[at..at + 5120], 1e-5);
    }
    let (sharp, at) = bend(&all);
    assert!(sharp < 0.002, "a step of {sharp} at {at}");
    Ok(())
}

/// When a plug-in tells what it needs, and in which block another graph takes
/// over, depends on other threads and processes. So either may be at any place in
/// a wave: no fade on the way may have a corner that is only small where the sound
/// happens to be quiet. Here the blocks are counted, so that every run has the same
/// moments. The same where one of the tracks is played live: what comes from the
/// rest goes on where it was, however much further ahead that has to be now.
#[test]
fn a_plugin_that_gets_later_has_no_corner_at_any_moment() -> Result<()> {
    const MOMENTS: usize = 16;
    let _dir = setup();
    for played in [&[][..], &[0], &[1], &[2]] {
        let (mut s, bus) = tones()?;
        let own = put(&mut s, track(2), &studio("late"))?;
        let shared = put(&mut s, Owner::Bus(bus), &studio("late"))?;
        let listens = put(&mut s, track(0), &studio("listen"))?;
        let key = routing::track_key(&mut s, 2)?;
        s.plugin_mut(listens).unwrap().key = Some(Tap { key, pre: true, first: false });
        routing::check(&s)?;
        let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        for seat in [own, shared, listens] {
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
            i.hurry(2000);
        }
        // The last one is more than the live part has room for until then.
        let turns = [(own, 3000), (shared, 1000), (own, 0), (shared, 4000), (shared, 0)];
        let mut all = vec![];
        for n in 0..MOMENTS {
            let (seat, frames) = turns[n % turns.len()];
            // The tones come around after 48000 / 55 frames, so these blocks
            // are all over the wave.
            all.extend(hear(&mut out, 1 + n * 5 % 12));
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            set(&mut s, seat, 0, frames.into());
            i.follow(plugin(&s, seat));
            let (told, end) = (all.len() + 12 * 512, Instant::now() + LONG);
            while i.latency() != frames || all.len() < told {
                all.extend(hear(&mut out, 1));
                assert_eq!(i.status(), Status::Running, "{frames}");
                assert!(Instant::now() < end, "{frames} never came");
                if i.latency() != frames {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            s.plugin_mut(seat).unwrap().note(i.has());
            let from = all.len() - 2;
            assert!(play.replace_live(&s, false, played)?, "{frames}");
            out.settle();
            all.extend(hear(&mut out, 26));
            let (sharp, at) = bend(&all[from..]);
            assert!(sharp < 0.001, "{played:?}, {n}: {frames} with a step of {sharp} at {at}");
        }
        let (sharp, at) = bend(&all);
        assert!(sharp < 0.001, "{played:?}: a step of {sharp} at {at}");
    }
    Ok(())
}

/// A busy computer may hold the song up at any moment, and then the plug-in takes
/// the change in while no block comes. Here the blocks wait for so many
/// milliseconds, since it goes by them whether the song is over: shorter than that
/// and longer, with the plug-in in a process of its own and inside of the program.
#[test]
fn a_change_while_the_song_is_held_up_has_no_corner() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let (mut s, bus) = tones()?;
        let own = put(&mut s, track(0), &studio("late"))?;
        let shared = put(&mut s, Owner::Bus(bus), &studio("late"))?;
        let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        for seat in [own, shared] {
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
            i.hurry(2000);
        }
        let mut all = hear(&mut out, 20);
        let turns = [(own, 3000), (shared, 2000), (own, 50), (shared, 0)];
        for (n, away) in [150, 90, 150, 270, 150, 270, 150, 90].into_iter().enumerate() {
            let (seat, frames) = turns[n % turns.len()];
            all.extend(hear(&mut out, n * 5 % 12));
            let i = live::find(plugin(&s, seat).uid()).context("not running")?;
            set(&mut s, seat, 0, frames.into());
            i.follow(plugin(&s, seat));
            let (from, end) = (all.len() - 2, Instant::now() + LONG);
            while i.latency() != frames {
                all.extend(hear(&mut out, 1));
                assert_eq!(i.status(), Status::Running, "{frames}");
                assert!(Instant::now() < end, "{frames} never came");
                thread::sleep(Duration::from_millis(away));
            }
            s.plugin_mut(seat).unwrap().note(i.has());
            assert!(play.replace_graph(&s, false)?, "{frames}");
            out.settle();
            all.extend(hear(&mut out, 26));
            let (sharp, at) = bend(&all[from..]);
            assert!(sharp < 0.001, "{apart:?}, {n}: {away} ms with a step of {sharp} at {at}");
        }
    }
    Ok(())
}

/// A bus that comes or goes is another list of strips that the rest hands to the
/// part that is played live, and what was made ahead for the older list is still
/// on its way then.
#[test]
fn a_bus_that_comes_while_a_track_is_played_live_is_not_heard() -> Result<()> {
    let _dir = setup();
    for played in [&[0][..], &[1], &[2]] {
        let (mut s, bus) = tones()?;
        let late = put(&mut s, Owner::Bus(bus), &studio("late"))?;
        set(&mut s, late, 0, 3000.);
        let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = live::find(plugin(&s, late).uid()).context("not running")?;
        assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
        i.hurry(2000);
        let mut all = hear(&mut out, 12);
        s.plugin_mut(late).unwrap().note(i.has());
        assert!(play.replace_live(&s, false, played)?);
        out.settle();
        all.extend(hear(&mut out, 26));
        let from = all.len() - 2;
        let mut more = None;
        for n in 0..8 {
            all.extend(hear(&mut out, 1 + n * 5 % 12));
            match more.take() {
                Some(bus) => routing::remove_bus(&mut s, bus)?,
                None => more = Some(s.routing.add("More")?),
            }
            assert!(play.replace_live(&s, false, played)?, "{n}");
            out.settle();
            all.extend(hear(&mut out, 14));
        }
        let (sharp, at) = bend(&all[from..]);
        assert!(sharp < 0.001, "{played:?}: a step of {sharp} at {at}");
    }
    Ok(())
}

/// However often and whenever a plug-in changes, no block finds it at rest.
#[test]
fn blocks_that_come_during_a_change_wait_for_it() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let mut s = song(1, 4_000_000)?;
        let seat = put(&mut s, track(0), &guest("shapes"))?;
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let i = running(&s, seat);
        play_until(&mut out, "offers", || i.offered(|o| o.layouts.len() == 2));
        let ids = i.offered(|o| [o.layouts[1].id, o.layouts[0].id]);
        // Many at once, so that blocks come at every moment of one.
        for round in 0..8 {
            for id in ids.into_iter().cycle().skip(round).take(25) {
                i.order(Job::Tell(Tell::Layout(id)));
            }
            i.listen();
            i.order(Job::Params);
            let end = Instant::now() + LONG;
            while !i.listen().iter().any(|w| matches!(w, Word::Params(_))) {
                hear(&mut out, 1);
                assert_eq!(i.status(), Status::Running, "{apart:?}");
                assert!(Instant::now() < end, "round {round} took too long");
            }
        }
        assert!(ids.map(Some).contains(&i.offered(|o| o.layout)));
    }
    Ok(())
}

/// The same without anything around it, where blocks follow each other closely.
#[test]
fn a_change_and_a_block_never_overlap() -> Result<()> {
    let _dir = setup();
    for plugin in [guest("shapes"), guest_vst3(2)] {
        let request = plugin.request(false, true, Wanted::default())?;
        let room = Arc::<room::Room>::default();
        room.editing.store(true, SeqCst);
        let effect: Arc<dyn Effect> = match kind(plugin.path()) == Some("clap") {
            true => Arc::new(clap::Clap::open(&request, &[], room)?),
            false => Arc::new(vst3::Vst3::open(&request, &[], room)?),
        };
        effect.arrange(Wanted::default())?;
        let over = Arc::new(AtomicBool::new(false));
        let count = Arc::new(AtomicU32::new(0));
        let blocks = {
            let (effect, over, count) = (effect.clone(), over.clone(), count.clone());
            thread::spawn(move || -> Result<()> {
                let (mut player, mut reply) = (Player::default(), vec![]);
                // No notes, and silence.
                let block = [0; 4 + 8 * BLOCK];
                while !over.load(SeqCst) {
                    reply.clear();
                    player.play(effect.as_ref(), helper::PROCESS, &block, &mut reply)?;
                    count.fetch_add(1, SeqCst);
                }
                Ok(())
            })
        };
        // A busy computer may take its time to begin with the blocks. They come
        // before the changes, and in between.
        let end = Instant::now() + LONG;
        while count.load(SeqCst) == 0 && !blocks.is_finished() {
            assert!(Instant::now() < end, "no block came");
            thread::sleep(Duration::from_micros(50));
        }
        let first = count.load(SeqCst);
        let on = |i: &u32| *i < 300 || count.load(SeqCst) == first && Instant::now() < end;
        let changed = (0..).take_while(on).try_for_each(|i| match kind(plugin.path()) {
            Some("clap") => effect.told(&Tell::Layout(70 + i % 2)),
            _ => effect.arrange(Wanted {
                sides: u32::from(i % 2 == 0),
                ..Wanted::default()
            }),
        });
        over.store(true, SeqCst);
        blocks.join().expect("a block failed")?;
        changed?;
        assert!(count.load(SeqCst) > first);
    }
    Ok(())
}

/// Where no block comes in time to fade out, the sound dies away afterwards.
#[test]
fn a_change_between_two_late_blocks_does_not_click() {
    let room = room::Room::default();
    room.editing.store(true, SeqCst);
    let mut all = vec![];
    let mut block = |sound: bool| {
        let _turn = room.turn();
        let mut pcm = [if sound { 0.5 } else { 0. }; 1024];
        let mut outs = [if sound { -0.25 } else { 0. }; 2048];
        room.veil.draw([&mut pcm, &mut outs], 512, Rate::FILE);
        for (x, y) in pcm.iter().zip(&outs[1024..]) {
            assert!((x / -2. - y).abs() < 1e-6);
        }
        all.extend(pcm.iter().step_by(2).copied());
    };
    let change = || {
        // Longer than a block can be away.
        thread::sleep(Duration::from_millis(300));
        let _change = room.change();
        room.reopen(1024);
    };
    block(true);
    block(true);
    change();
    // The plugin is silent for as long as it is late.
    block(false);
    // Another one ahead of the end of the first.
    change();
    (0..2).for_each(|_| block(false));
    (0..3).for_each(|_| block(true));
    // Playback that begins anew begins at once, whatever came before.
    change();
    thread::sleep(Duration::from_millis(300));
    room.veil.anew();
    block(true);
    let (last, before) = (all.split_off(8 * 512), all);
    assert!(last.iter().all(|x| *x == 0.5));
    assert_eq!((before[1023], before[2047]), (0.5, 0.));
    assert!(before.windows(2).all(|w| (w[0] - w[1]).abs() < 0.003));
    assert_eq!(before.last(), Some(&0.5));
}

/// A wave that is on its way goes on for a moment, so there is no corner either,
/// wherever in the wave the break comes and however short the blocks are.
#[test]
fn a_wave_between_two_late_blocks_has_no_corner() {
    for (size, place) in [(256, 0.), (256, 1.6), (64, 0.8), (16, 3.1)] {
        let room = room::Room::default();
        room.editing.store(true, SeqCst);
        let mut all = vec![];
        let mut at = 0;
        let mut blocks = |count: usize| {
            for _ in 0..count {
                let wave = |i: usize| 0.2 * ((at + i) as f32 * 0.03 + place).sin();
                let mut pcm: Vec<f32> = (0..2 * size).map(|i| wave(i / 2)).collect();
                room.veil.draw([&mut pcm, &mut []], size, Rate::FILE);
                all.extend(pcm.iter().step_by(2).copied());
                at += size;
            }
        };
        blocks(512 / size);
        for _ in 0..2 {
            thread::sleep(Duration::from_millis(300));
            drop(room.change());
            room.reopen(300);
            blocks(2048 / size);
        }
        let (sharp, at) = bend(&all);
        assert!(sharp < 0.0015, "{size} frames: a corner of {sharp} at {at}");
        assert_eq!(all.len(), 512 + 2 * 2048);
    }
}

/// Drum hits in a clip that goes around every bar, which come up to `early`
/// milliseconds before their beat, and a tone beside them.
fn early(early: i16) -> Result<Session> {
    use crate::audio::instruments::{pad_place, percussion, Kind, Patch};
    use session::{clips::Looping, notefx, sequence::instrument_track, Note, Sequence, BAR};
    let (mut s, _) = tones()?;
    s.tracks.truncate(1);
    s.tracks[0].lane.volume = 0.1;
    let mut kit = Patch::new(Kind::Drums);
    let dry = percussion::NAMES.iter().position(|n| *n == "Rimshot");
    kit.dress(0, dry.context("no such drum")?);
    kit.put(pad_place(0, 2), 15.);
    let mut q = Sequence::new(120, 12);
    q.play_with(kit);
    let t = instrument_track("Hits".into(), q, 0, vec![])?;
    s.tracks.insert(0, t);
    s.tracks[0].lane.clips.clear();
    let note = |beat: u32| Note {
        tick: beat * 480,
        key: 36,
        len: 200,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    s.lay_notes(0, 0, 12 * 96_000, (0..4).map(note).collect())?;
    s.loop_clips(&[(0, 0)], Looping::Ticks(0, BAR))?;
    let human = notefx::Device::new(notefx::Kind::Humanize);
    let human = human.with(0, 0).with(1, 0).with(4, early);
    s.tracks[0].lane.sequence.as_mut().unwrap().fx.0.push(human);
    s.conform()?;
    s.check_whole()?;
    Ok(s)
}
/// Where hits begin that come after silence.
fn hits(pcm: &[f32]) -> Vec<usize> {
    let (mut still, mut out) = (1000, vec![]);
    for (i, x) in pcm.iter().enumerate() {
        still += 1;
        if x.abs() > 1e-6 {
            if still > 300 {
                out.push(i);
            }
            still = 0;
        }
    }
    out
}

/// Notes that come early are made ahead by one wait, and what a plug-in needs
/// is another one. Neither is heard, not even where one of them changes while a
/// clip goes around.
#[test]
fn early_notes_and_late_plugins_wait_for_each_other() -> Result<()> {
    use crate::audio::automation::{self as auto, Param, Point, Shape};
    let _dir = setup();
    const EARLY: usize = 60 * 48;
    let mut s = early(60)?;
    let mut alone = s.clone();
    alone.tracks[1].lane.mute = true;
    let found = hits(&left(&render(&alone)?));
    assert_eq!(found.len(), 48);
    let before = |(i, at): (usize, &usize)| (i * 24_000).checked_sub(*at);
    let before: Vec<_> = found.iter().enumerate().map(before).collect();
    println!("frames ahead of the beat: {before:?}");
    // None is late, but for the frames that the sound itself begins with, and
    // none is earlier than was said. Each time around begins with its own first
    // beat, and nothing is heard ahead of that.
    for (i, at) in found.iter().enumerate() {
        let room = if i % 4 == 0 { 0 } else { EARLY };
        assert!((i * 24_000 - room..i * 24_000 + 4).contains(at), "{i}: {at}");
    }
    assert!(before.iter().flatten().max() > Some(&(EARLY / 2)));

    // A plug-in behind them, one beside them, and both change what they need.
    let plain = left(&render(&s)?);
    let own = put(&mut s, track(0), &studio("late"))?;
    let other = put(&mut s, track(1), &studio("late"))?;
    close(&plain, &left(&render(&s)?), 1e-5);
    let turns = [(own, 3000), (other, 4000), (own, 50), (other, 0)];
    let (all, done) = turned(&mut s, &turns)?;
    assert_eq!(done.len(), turns.len());
    for at in done {
        close(&plain[at..at + 5120], &all[at..at + 5120], 1e-5);
    }

    // The other way around: the plug-ins stay, and notes come earlier, later
    // and not early at all.
    let (play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
    let mut all = hear(&mut out, 20);
    for ms in [120, 0, 35] {
        let q = s.tracks[0].lane.sequence.as_mut().unwrap();
        q.fx.0[0].put(4, ms);
        s.conform()?;
        assert!(play.replace_graph(&s, false)?, "{ms}");
        out.settle();
        all.extend(hear(&mut out, 40));
        let at = all.len();
        all.extend(hear(&mut out, 50));
        let want = left(&render(&s)?);
        close(&want[at..all.len()], &all[at..], 1e-5);
    }
    drop(play);

    // And while it moves by itself, the wait is the longest one it may need.
    let mut s = early(0)?;
    auto::settle_notes(&mut s.tracks[0].lane);
    let mut list = auto::list(&s, track(0)).into_iter();
    let to = list.find(|p| matches!(p, Param::Notes { param: 4, .. }));
    let to = to.context("no lane")?;
    let line = vec![Point::new(0, 0., Shape::Linear), Point::new(6 * 96_000, 1., Shape::Hold)];
    auto::store(&mut s, track(0), &to, line)?;
    let plain = left(&render(&s)?);
    let own = put(&mut s, track(0), &studio("late"))?;
    close(&plain, &left(&render(&s)?), 1e-5);
    let (all, done) = turned(&mut s, &[(own, 2500), (own, 10)])?;
    for at in done {
        close(&plain[at..at + 5120], &all[at..at + 5120], 1e-5);
    }
    s.tracks[1].lane.mute = true;
    let found = hits(&left(&render(&s)?));
    let ahead = |i: usize, at: usize| (i * 24_000) as f64 - at as f64;
    let most = found.iter().enumerate().map(|(i, at)| ahead(i, *at)).fold(0., f64::max);
    assert!((4_800. ..=9_600.).contains(&most), "{most}");
    Ok(())
}

/// A file is made with the time that a plug-in takes as its curve has it where
/// the mix begins, and not as the knob behind the curve would have it. What
/// plays hears of it and is made again, so both are in step.
#[test]
fn a_file_is_in_step_with_a_plugin_that_a_curve_makes_late() -> Result<()> {
    let _dir = setup();
    let mut s = song(3, 9000)?;
    let group = s.routing.add("Group")?;
    s.tracks[1].lane.routing.output = routing::Output::Bus(group);
    let plain = render(&s)?;
    let late = studio("late");
    for (owner, frames) in [(track(0), 3000.), (Owner::Bus(group), 777.)] {
        let seat = put(&mut s, owner, &late)?;
        let session::hosted::Spot::Module(module) = seat.spot else {
            unreachable!("an effect is a device");
        };
        let at = Param::Hosted { module, id: 1000 };
        let line = vec![Point::new(0, frames / 4096., Shape::Hold)];
        automation::store(&mut s, owner, &at, line)?;
        // The knob stays where it was.
        assert_eq!(plugin(&s, seat).latency(Rate::FILE), 100);
    }
    close(&plain, &render(&s)?, 1e-5);
    // The same where nothing but a relative curve moves it: that counts once.
    let mut over = s.clone();
    let hosted = |p: &Param| matches!(p, Param::Hosted { .. });
    let all = automation::list(&s, track(0));
    let at = all.iter().find(|p| hosted(p)).context("no setting")?;
    automation::store(&mut over, track(0), at, vec![])?;
    let up = vec![Point::new(0, 0.5 + 500. / 4096., Shape::Hold)];
    automation::store(&mut over, track(0), &at.kind(Some(automation::Layer::Add)), up)?;
    close(&plain, &render(&over)?, 1e-5);
    // And in projects at other rates, where a plug-in tells other frames.
    for rate in [Rate::ALL[0], Rate::ALL[3]] {
        let (mut dry, mut late) = (song(3, 9000)?, s.clone());
        (dry.chosen, late.chosen) = (rate, rate);
        let [dry, late] = [&dry, &late].map(|s| render(&s.at_own()));
        close(&dry?, &late?, 1e-5);
    }
    // And from the middle of the song.
    let (mut dry, mut wet) = (Graph::new(&song(3, 9000)?, 4000, false)?, Graph::new(&s, 4000, false)?);
    let (mut a, mut b) = ([[0.; 2]; BLOCK], [[0.; 2]; BLOCK]);
    for _ in 0..10 {
        assert_eq!(dry.block(&mut a)?, wet.block(&mut b)?);
        close(a.as_flattened(), b.as_flattened(), 1e-5);
    }
    Ok(())
}
