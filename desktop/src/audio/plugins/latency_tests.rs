// SPDX-License-Identifier: GPL-3.0-or-later
//! A plug-in that needs more or less time than before, while the song plays:
//! nothing clicks, and every track is in step again afterwards, to the frame.
use super::{
    live::{self, Status},
    live_tests::{hear, left, plugin, LONG},
    studio_tests::{close, put, set, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{automation::Owner, routing, tests::render, Playback, RATE},
    session::{self, hosted::Seat, Session},
};

/// Tracks with a tone each, the second of them through a bus.
fn tones() -> Result<(Session, u16)> {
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
fn bend(x: &[f32]) -> (f32, usize) {
    let all = x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs());
    let sharper = |a: (f32, usize), b: (f32, usize)| if b.0 > a.0 { b } else { a };
    all.zip(1..).fold((0., 0), sharper)
}

/// Plays while the two late plug-ins change what they need, one after the
/// other. Returns all of it, and where each change was over.
fn turned(s: &mut Session, late: &[(Seat, u32)]) -> Result<(Vec<f32>, Vec<usize>)> {
    let (play, mut out) = Playback::simulated(s, 0, false, RATE)?;
    let mut all = hear(&mut out, 20);
    let mut done = vec![];
    for &(seat, frames) in late {
        let i = live::find(plugin(s, seat).uid()).context("not running")?;
        i.hurry(200);
        set(s, seat, 0, frames.into());
        i.follow(plugin(s, seat));
        let end = Instant::now() + LONG;
        while i.latency() != frames {
            all.extend(hear(&mut out, 1));
            assert!(Instant::now() < end && i.status() == Status::Running);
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
    s.plugin_mut(listens).unwrap().key = Some(Tap { key, pre: true });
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
