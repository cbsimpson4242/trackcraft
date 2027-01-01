// SPDX-License-Identifier: GPL-3.0-or-later
//! The guests among the tracks of a mix: what goes from one to the other, on
//! any number of threads, live and exported.
use super::{
    guest_tests::{guest, guest_vst3, play_until, running},
    live::{self, Job},
    live_tests::{hear, left, plugin, LONG},
    studio_tests::{close, notes, put, song, track},
    tests::setup,
    *,
};
use crate::{
    audio::{
        automation::{self, Owner, Point, Shape},
        device_tests::allocations,
        graph_tests::assert_same,
        pool::FORCED,
        routing::{self, Output},
        tests::render,
        Graph, Playback, BLOCK, RATE,
    },
    session::{
        hosted::{Player, Seat, Spot},
        Session,
    },
};
use std::sync::atomic::Ordering::SeqCst;

/// Guests of both formats all over a mix: an instrument with a note effect in
/// front of it, inserts, one that listens to another track, one on a bus and
/// one that is late, with curves on some of them.
pub(super) fn crowd() -> Result<Session> {
    let mut s = song(4, 40_000)?;
    for vst3 in [false, true] {
        s.tracks.push(notes(&[
            (0, 60, 480, 100),
            (500, 60, 300, 70),
            (900, 60, 400, 120),
        ])?);
        let i = s.tracks.len() - 1;
        let new = match vst3 {
            true => guest_vst3(1),
            false => guest("kit"),
        };
        put(&mut s, track(i), &new)?;
    }
    put(&mut s, track(0), &guest("crew"))?;
    put(&mut s, track(0), &guest("rings"))?;
    let listens = put(&mut s, track(1), &guest("shapes"))?;
    let key = routing::track_key(&mut s, 0)?;
    s.plugin_mut(listens).context("gone")?.key = Some(Tap { key, pre: false, first: false });
    put(&mut s, track(2), &guest_vst3(2))?;
    let late = put(&mut s, track(2), &guest_vst3(3))?;
    let new = s.plugin_mut(late).context("gone")?;
    new.set(4, 0.4)?;
    // It says how late it is when it is opened with that setting.
    let new = new.refresh()?.refresh()?;
    assert_eq!(new.latency(Rate::FILE), 400);
    *s.plugin_mut(late).context("gone")? = new;
    let bus = s.routing.add("Group")?;
    s.tracks[3].lane.routing.output = Output::Bus(bus);
    s.tracks[5].lane.routing.output = Output::Bus(bus);
    put(&mut s, Owner::Bus(bus), &guest("purpose"))?;
    put(&mut s, Owner::Bus(bus), &guest_vst3(2))?;
    let Spot::Module(module) = late.spot else {
        panic!("{late:?}");
    };
    let line = vec![
        Point::new(0, 0.1, Shape::Linear),
        Point::new(30_000, 0.9, Shape::Linear),
    ];
    automation::store(
        &mut s,
        track(2),
        &automation::Param::Hosted { module, id: 2 },
        line,
    )?;
    routing::check(&s)?;
    Ok(s)
}

#[test]
fn a_crowd_of_guests_is_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let s = crowd()?;
    let still = render(&s)?;
    assert!(still.iter().any(|x| x.abs() > 0.05));
    for seed in 0..2 {
        assert_same(&s, seed, 12_000, 1)?;
    }
    for threads in [1, 2, 3, 4, 8] {
        FORCED.set(threads);
        let exported = render(&s);
        let played = (|| {
            let (mut p, mut out) = Playback::simulated(&s, 0, false, RATE)?;
            let all = hear(&mut out, 40);
            p.stop()?;
            anyhow::Ok(all)
        })();
        FORCED.set(0);
        assert!(exported? == still, "export on {threads}");
        let want = left(&still).into_iter().map(|x| x.clamp(-1., 1.));
        let played = played?;
        let want: Vec<f32> = want.take(played.len()).collect();
        assert!(played == want, "live on {threads}");
    }
    Ok(())
}

/// The second input of a plug-in hears the track that it is told to, which
/// wakes that input up.
#[test]
fn a_guest_hears_another_track_in_step() -> Result<()> {
    let _dir = setup();
    let mut s = song(2, 30_000)?;
    let both = render(&s)?;
    let seat = put(&mut s, track(1), &guest("shapes"))?;
    let key = routing::track_key(&mut s, 0)?;
    assert_eq!(render(&s)?, both, "nothing to hear yet");
    s.plugin_mut(seat).context("gone")?.key = Some(Tap { key, pre: true, first: false });
    let mut one = s.clone();
    one.tracks.truncate(1);
    let first = render(&one)?;
    let want: Vec<f32> = both.iter().zip(&first).map(|(a, b)| a + b).collect();
    close(&render(&s)?, &want, 1e-6);
    Ok(())
}

/// An exclusive message of a note effect goes to the instrument behind it, in
/// the same block, and what that one says is its own.
#[test]
fn messages_go_from_a_note_effect_to_the_instrument() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let mut s = song(1, 2_000_000)?;
        s.tracks = vec![notes(&[(0, 60, 24, 100)])?];
        let own = put(&mut s, track(0), &guest("kit"))?;
        let mut first = guest("kit");
        first.renew();
        s.tracks[0].lane.players.push(Player {
            plugin: first,
            on: true,
            off: false,
        });
        let first = Seat {
            owner: track(0),
            way: Default::default(),
            spot: Spot::Player(0),
        };
        let (_play, mut out) = Playback::simulated(&s, 0, false, RATE)?;
        let (a, b) = (running(&s, first), running(&s, own));
        a.order(Job::Exclusive(vec![0xf0, 1, 2, 3, 0xf7]));
        play_until(&mut out, "both", || b.longs.load(SeqCst) == 1);
        assert_eq!(a.exclusive(), [[0xf0, 2, 3, 4, 0xf7]]);
        assert_eq!(b.exclusive(), [[0xf0, 3, 4, 5, 0xf7]]);
        // The largest one makes its way as well.
        let mut big = vec![7; long::LONGEST];
        (big[0], big[long::LONGEST - 1]) = (0xf0, 0xf7);
        a.order(Job::Exclusive(big.clone()));
        play_until(&mut out, "a long one", || b.longs.load(SeqCst) == 2);
        big[1..long::LONGEST - 1].fill(9);
        assert_eq!(b.exclusive(), [big]);
        assert_eq!((a.dropped.load(SeqCst), b.dropped.load(SeqCst)), (0, 0));
    }
    Ok(())
}

/// None of what the guests do costs the audio thread an allocation, wherever
/// they run, not even the longest messages or more of them than there is room
/// for.
#[test]
fn guests_and_their_messages_do_not_allocate() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let s = crowd()?;
        let tenant = live::fresh();
        let _held = crate::audio::hosted::load(&s);
        let stage = live::Stage::enter(tenant);
        let mut g = Graph::new(&s, 0, false)?;
        drop(stage);
        for (_, on, p) in s.seats() {
            assert!(on && live::find(p.uid()).unwrap().ready(Instant::now() + LONG));
        }
        let mut out = [[0f32; 2]; BLOCK];
        for _ in 0..20 {
            g.block(&mut out)?;
        }
        let kit = s.tracks[4].lane.plugin.as_ref().context("gone")?;
        let kit = live::find(kit.uid()).context("not running")?;
        let mut big = vec![7; long::LONGEST];
        (big[0], big[long::LONGEST - 1]) = (0xf0, 0xf7);
        for _ in 0..4 {
            kit.order(Job::Exclusive(big.clone()));
            kit.order(Job::Exclusive(vec![0xf0, 1, 0xf7]));
        }
        let end = Instant::now() + LONG;
        let mut count = 0;
        while kit.longs.load(SeqCst) + kit.dropped.load(SeqCst) < 8 {
            count += allocations(|| {
                g.block(&mut out).unwrap();
            });
            assert!(Instant::now() < end, "{apart:?}: the messages are late");
            thread::sleep(Duration::from_millis(1));
        }
        assert!(kit.longs.load(SeqCst) > 0);
        assert_eq!(count, 0, "{apart:?}");
        assert!(plugin(&s, s.seats()[0].0).approved());
    }
    Ok(())
}
