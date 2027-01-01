// SPDX-License-Identifier: GPL-3.0-or-later
//! Plug-ins in a song that keeps time with others: while a clock corrects the
//! speed, over a jump to another place, and from an exact moment on.
use super::{
    guest_mix_tests::crowd,
    latency_tests::{bend, tones},
    live::{self, Instance, Status},
    live_tests::{left, plugin, LONG},
    studio_tests::{put, set, song, studio, track},
    tests::setup,
    *,
};
use crate::{
    audio::{
        automation::Owner, device_tests::allocations, performance::Clock, pool::FORCED,
        simulated::Output, takes, tests::render, Begin, Playback, BLEND, BLOCK, RATE,
    },
    session::{hosted::Seat, Bpm, Session},
};

const CALL: usize = 512;
/// A device that calls whenever it should.
struct Device {
    out: Output,
    base: Instant,
    calls: usize,
}
impl Device {
    fn new(out: Output) -> Self {
        Self {
            out,
            base: Instant::now() + Duration::from_secs(60),
            calls: 0,
        }
    }
    fn at(&self, frames: f64) -> Instant {
        self.base + Duration::from_secs_f64(frames / RATE as f64)
    }
    fn call(&mut self) -> Vec<f32> {
        let at = self.at((self.calls * CALL) as f64);
        self.calls += 1;
        self.out.play(CALL, at)
    }
    fn calls(&mut self, count: usize) -> Vec<f32> {
        (0..count).flat_map(|_| self.call()).collect()
    }
    /// The same, each with the frame that the clock says it begins with.
    fn counted(&mut self, clock: &Clock, count: usize) -> Vec<(f64, Vec<f32>)> {
        let mut one = || {
            let heard = self.call();
            (clock.heard().unwrap().frame, heard)
        };
        (0..count).map(|_| one()).collect()
    }
}
fn ready(s: &Session, seat: Seat) -> Arc<Instance> {
    let i = live::find(plugin(s, seat).uid()).expect("not running");
    assert!(i.ready(Instant::now() + LONG), "{:?}", i.status());
    i.hurry(2000);
    i
}
/// Another latency for a plug-in that runs, which the song knows of afterwards.
fn later(
    s: &mut Session,
    seat: Seat,
    frames: u32,
    mut meanwhile: impl FnMut(),
) -> Result<Arc<Instance>> {
    let i = ready(s, seat);
    set(s, seat, 0, frames.into());
    i.follow(plugin(s, seat));
    let end = Instant::now() + LONG;
    while i.latency() != frames {
        meanwhile();
        assert_eq!(i.status(), Status::Running, "{frames}");
        assert!(Instant::now() < end, "{frames} never came");
        thread::sleep(Duration::from_millis(5));
    }
    s.plugin_mut(seat).unwrap().note(i.has());
    Ok(i)
}
/// The song at a place between two frames.
fn between(x: &[f32], at: f64) -> f32 {
    let (i, part) = (at.floor() as usize, at.fract() as f32);
    x[i] * (1. - part) + x[i + 1] * part
}
/// That what is heard is what the clock says.
fn as_counted(plain: &[f32], heard: &[(f64, Vec<f32>)]) {
    for two in heard.windows(2) {
        let (from, to) = (two[0].0, two[1].0);
        let pace = (to - from) / CALL as f64;
        assert!((pace - 1.).abs() < 0.01, "{from} to {to}");
        for (k, x) in two[0].1.iter().enumerate() {
            let want = between(plain, from + k as f64 * pace);
            // The tones move by up to 0.013 from one frame to the next.
            assert!((x - want).abs() < 0.03, "{from} + {k}: {x} and {want}");
        }
    }
}

#[test]
fn another_latency_under_a_corrected_clock_neither_clicks_nor_moves_the_count() -> Result<()> {
    let _dir = setup();
    for apart in [Apart::Own, Apart::Inside] {
        Rules::set_all(apart)?;
        let (mut s, bus) = tones()?;
        let plain = left(&render(&s)?);
        let own = put(&mut s, track(0), &studio("late"))?;
        let shared = put(&mut s, Owner::Bus(bus), &studio("late"))?;
        let (play, out) = Playback::simulated(&s, 0, false, RATE)?;
        let (mut device, clock) = (Device::new(out), play.clock());
        ready(&s, own);
        ready(&s, shared);
        let mut all = vec![];
        for (seat, frames, by) in [
            (own, 3000, 0.003),
            (shared, 2000, -0.003),
            (own, 0, 0.001),
            (shared, 4000, -0.004),
        ] {
            play.steer(by);
            let first = device.counted(&clock, 12);
            as_counted(&plain, &first);
            all.extend(first.into_iter().flat_map(|x| x.1));
            later(&mut s, seat, frames, || all.extend(device.call()))?;
            assert!(play.replace_graph(&s, false)?);
            device.out.settle();
            all.extend(device.calls(32));
            // In step with each other, and where the clock says they are.
            let then = device.counted(&clock, 12);
            as_counted(&plain, &then);
            all.extend(then.into_iter().flat_map(|x| x.1));
        }
        let (sharp, at) = bend(&all);
        assert!(sharp < 0.002, "{apart:?}: a step of {sharp} at {at}");
        let h = clock.heard().unwrap();
        assert_eq!(h.device, ((device.calls - 1) * CALL) as f64);
    }
    Ok(())
}

#[test]
fn a_song_is_handed_on_while_a_plugin_fades() -> Result<()> {
    let _dir = setup();
    let (mut s, _) = tones()?;
    let plain = left(&render(&s)?);
    let seat = put(&mut s, track(0), &studio("late"))?;
    let (mut a, out) = Playback::simulated(&s, 0, false, RATE)?;
    let mut device = Device::new(out);
    ready(&s, seat);
    let mut all = device.calls(20);
    // It is told while it plays, and the other song follows at once.
    let first = later(&mut s, seat, 3000, || all.extend(device.call()))?;
    let turn = all.len() as u64 + 700;
    let b = a.hand_over(&s, turn, false, None, Default::default(), turn as f64)?;
    let mut b = b.context("no device")?;
    let second = ready(&s, seat);
    assert!(!Arc::ptr_eq(&first, &second), "both are heard at a time");
    let at = all.len();
    all.extend(device.calls(8));
    let clock = b.clock();
    as_counted(&plain, &device.counted(&clock, 30));
    let (sharp, bent) = bend(&all);
    assert!(
        sharp < 0.002,
        "a step of {sharp} at {bent}, turned after {at}"
    );
    assert_eq!(b.faded(), 1);
    // The first one ends. Whatever is made anew later stays with the second.
    a.stop()?;
    drop((a, first));
    let on = later(&mut s, seat, 100, || drop(device.call()))?;
    assert!(Arc::ptr_eq(&on, &second));
    assert!(b.replace_graph(&s, false)?);
    device.out.settle();
    device.calls(32);
    as_counted(&plain, &device.counted(&clock, 12));
    assert!(Arc::ptr_eq(&second, &ready(&s, seat)));
    Ok(())
}

#[test]
fn the_callback_allocates_nothing_while_plugins_change_and_songs_follow() -> Result<()> {
    let _dir = setup();
    let (mut s, _) = tones()?;
    let seat = put(&mut s, track(0), &studio("late"))?;
    let (mut a, out) = Playback::simulated(&s, 0, false, RATE)?;
    a.steer(0.003);
    let mut device = Device::new(out);
    ready(&s, seat);
    let mut data = vec![0f32; 2 * CALL];
    let mut count = 0;
    let mut call = |device: &mut Device| {
        device.out.waits(CALL);
        let at = device.at((device.calls * CALL) as f64);
        device.calls += 1;
        count += allocations(|| device.out.fill_at(&mut data, at));
    };
    (0..10).for_each(|_| call(&mut device));
    later(&mut s, seat, 2500, || call(&mut device))?;
    assert!(a.replace_graph(&s, false)?);
    (0..10).for_each(|_| call(&mut device));
    let turn = a.performed() + 3000;
    let b = a.hand_over(&s, 90_000, false, None, Default::default(), turn as f64)?;
    let mut b = b.context("no device")?;
    (0..40).for_each(|_| call(&mut device));
    assert_eq!((count, b.faded()), (0, 1));
    Ok(())
}

#[test]
fn a_song_that_follows_sounds_the_same_on_any_number_of_threads() -> Result<()> {
    let _dir = setup();
    let s = crowd()?;
    let (turn, to) = (6_000u64, 15_000u64);
    let one = |threads: usize| -> Result<(Vec<f32>, Vec<f32>)> {
        FORCED.set(threads);
        let all = (|| {
            let (mut a, out) = Playback::simulated(&s, 0, false, RATE)?;
            let mut device = Device::new(out);
            let mut heard = device.calls(4);
            let roll = Default::default();
            let start = to - BLEND;
            let b = a.hand_over(&s, start, false, None, roll, (turn - BLEND) as f64)?;
            let _b = b.context("no device")?;
            heard.extend(device.calls(40));
            // The same as one that begins there by itself.
            let (_p, out) = Playback::simulated(&s, start, false, RATE)?;
            anyhow::Ok((heard, Device::new(out).calls(30)))
        })();
        FORCED.set(0);
        all
    };
    let (first, alone) = one(1)?;
    let still: Vec<f32> = left(&render(&s)?);
    let still: Vec<f32> = still.into_iter().map(|x| x.clamp(-1., 1.)).collect();
    let before = (turn - BLEND) as usize;
    assert!(first[..before] == still[..before], "as exported");
    let rest = &alone[BLEND as usize..];
    assert!(rest.iter().any(|x| x.abs() > 0.01));
    assert!(
        first[turn as usize..][..rest.len()] == *rest,
        "from the turn on"
    );
    for threads in [2, 3, 4, 8] {
        let (other, _) = one(threads)?;
        assert!(other == first, "{threads} threads");
    }
    Ok(())
}

/// A song in which a plug-in plays one of the things it is told about where it
/// is, a thousandth of it.
fn told(what: u32) -> Result<(Session, Seat)> {
    let mut s = song(1, 960_000)?;
    let seat = put(&mut s, track(0), &studio("place"))?;
    set(&mut s, seat, 0, what.into());
    Ok((s, seat))
}

#[test]
fn plugins_know_where_a_song_is_that_a_clock_corrects_and_moves() -> Result<()> {
    let _dir = setup();
    let slack = (BLOCK + 8) as f64 / RATE as f64;
    let second = RATE as f64;
    let (s, _) = told(9)?;
    let (mut a, out) = Playback::simulated(&s, 0, false, RATE)?;
    let (mut device, clock) = (Device::new(out), a.clock());
    let told_here = |heard: Vec<(f64, Vec<f32>)>| {
        for (frame, x) in heard {
            // It is told once for a block, where that begins.
            let (now, told) = (frame / second, f64::from(x[0]) * 1000.);
            let since = now - told;
            assert!((-1e-3..slack + 1e-3).contains(&since), "{now} and {told}");
        }
    };
    for by in [0.004, -0.004, 0.] {
        a.steer(by);
        told_here(device.counted(&clock, 60));
    }
    // To another place, and from there on with that one.
    let count = a.performed() + 4_000;
    let b = a.hand_over(&s, 480_000, false, None, Default::default(), count as f64)?;
    let b = b.context("no device")?;
    device.calls(20);
    let clock = b.clock();
    b.steer(0.004);
    let heard = device.counted(&clock, 40);
    assert!(heard[0].0 > 480_000. && heard[0].0 < 500_000.);
    told_here(heard);
    Ok(())
}

#[test]
fn plugins_are_told_the_tempo_the_bar_and_the_loop_that_follow() -> Result<()> {
    let _dir = setup();
    // At 120 a bar lasts 96,000 frames, and at 90 it is 128,000.
    for (what, before, after) in [
        (0, 120., 90.),
        (3, 0., 4.),
        (4, 0., 1.),
        (6, 0., 1.),
        (7, 0., 4.),
        (8, 0., 8.),
    ] {
        let (s, _) = told(what)?;
        let (mut a, out) = Playback::simulated(&s, 0, false, RATE)?;
        let mut device = Device::new(out);
        let first = device.calls(8);
        let near = |x: f32, y: f32| (x * 1000. - y).abs() < 0.01;
        assert!(first.iter().all(|x| near(*x, before)), "{what}");
        let mut next = s.clone();
        next.bpm = Bpm::whole(90);
        next.cycle = Some((128_000, 256_000));
        let count = a.performed() + 3_000;
        let b = a.hand_over(&next, 140_000, true, None, Default::default(), count as f64)?;
        let _b = b.context("no device")?;
        device.calls(16);
        let then = device.calls(16);
        let wrong = then.iter().find(|x| !near(**x, after));
        assert_eq!(wrong, None, "{what} is {after}");
    }
    Ok(())
}

#[test]
fn plugins_hear_of_an_exact_start_with_its_first_frame() -> Result<()> {
    let _dir = setup();
    for (what, want) in [(9, 1.), (2, 2.), (0, 120.)] {
        let (s, _) = told(what)?;
        for wait in [1usize, 700, 10_000] {
            let base = Instant::now() + Duration::from_secs(60);
            let roll = takes::Roll {
                begin: Some(Begin::At(
                    base + Duration::from_secs_f64(wait as f64 / RATE as f64),
                )),
                ..Default::default()
            };
            let (_p, out) = Playback::simulated_roll(&s, 48_000, false, RATE, None, roll)?;
            let mut device = Device::new(out);
            device.base = base;
            let heard = device.calls(24);
            assert!(heard[..wait].iter().all(|x| *x == 0.));
            let first = heard[wait] * 1000.;
            assert!((first - want).abs() < 0.01, "{what}: {first} after {wait}");
        }
    }
    Ok(())
}

/// What a device says about its delay goes on being right with a plug-in that
/// is late, which the song has made up for already.
#[test]
fn a_late_plugin_does_not_move_what_is_at_the_speakers() -> Result<()> {
    let _dir = setup();
    let (mut s, _) = tones()?;
    let plain = left(&render(&s)?);
    let seat = put(&mut s, track(1), &studio("late"))?;
    set(&mut s, seat, 0, 4096.);
    // It says how late it is when it is opened with that setting.
    let new = plugin(&s, seat).refresh()?.refresh()?;
    assert_eq!(new.latency(Rate::FILE), 4096);
    *s.plugin_mut(seat).context("gone")? = new;
    let base = Instant::now() + Duration::from_secs(60);
    let wait = 9_000.;
    let roll = takes::Roll {
        begin: Some(Begin::At(
            base + Duration::from_secs_f64(wait / RATE as f64),
        )),
        ..Default::default()
    };
    let (p, out) = Playback::simulated_roll(&s, 0, false, RATE, None, roll)?;
    out.delay(1_200);
    let mut device = Device::new(out);
    device.base = base;
    let heard = device.calls(40);
    let from = 9_000 - 1_200;
    assert!(heard[..from].iter().all(|x| *x == 0.));
    for (x, y) in heard[from..].iter().zip(&plain) {
        assert!((x - y).abs() < 1e-5, "{x} and {y}");
    }
    // The first frame of the last call leaves so much before it is heard.
    let h = p.clock().heard().unwrap();
    let due = device.at((39 * CALL + 1_200) as f64);
    let off = h.at.max(due) - h.at.min(due);
    assert!(off < Duration::from_micros(50), "{off:?}");
    assert!((h.frame - (39 * CALL - from) as f64).abs() < 1.5, "{h:?}");
    Ok(())
}
