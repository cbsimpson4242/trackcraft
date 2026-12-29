// SPDX-License-Identifier: GPL-3.0-or-later
//! Voltages at the connectors of the simulated device, to the frame.
use super::*;
use crate::session::{
    tempo::{self, Meter, Point},
    Bpm,
};
use sound::Kind;

/// A device of any kind with some settings by name.
pub(super) fn made(kind: Kind, id: u16, all: &[(&str, f32)]) -> Module {
    let mut m = Module::new(kind);
    m.id = id;
    all.iter().for_each(|(name, v)| set(&mut m, name, *v));
    m
}
pub(super) fn chain(modules: Vec<Module>) -> sound::Patch {
    sound::Patch {
        enabled: true,
        modules,
        ..Default::default()
    }
}
pub(super) fn to(n: u8) -> f32 {
    Jack::code(Some(Mono(n)))
}
const COMMON: Meter = Meter {
    at: 0,
    over: 4,
    under: 4,
};
/// A track that clicks every `apart` frames, with devices on it.
pub(super) fn guide(frames: u32, apart: u32, modules: Vec<Module>) -> Track {
    let mut t = track(
        "Guide",
        frames,
        move |n| {
            if n % apart == 0 {
                0.5
            } else {
                0.
            }
        },
    );
    t.lane.sound = chain(modules);
    t
}
/// One channel of all that was played.
pub(super) fn wire(d: &Double, c: usize) -> Vec<f32> {
    let b = d.bench();
    channel(b.tape.as_ref().expect("no tape"), b.outs, c)
}
/// Frames where a voltage goes up, and for how long it stays there.
pub(super) fn pulses(x: &[f32]) -> Vec<(usize, usize)> {
    let mut all = vec![];
    let mut from = None;
    for (i, v) in x.iter().enumerate() {
        match (from, *v != 0.) {
            (None, true) => from = Some(i),
            (Some(a), false) => {
                all.push((a, i - a));
                from = None;
            }
            _ => {}
        }
    }
    all.extend(from.map(|a| (a, x.len() - a)));
    all
}
pub(super) fn starts(x: &[f32]) -> Vec<usize> {
    pulses(x).into_iter().map(|p| p.0).collect()
}
/// Play `frames` of a song and tell where performance frame 0 was.
pub(super) fn heard(
    d: &Double,
    s: &Session,
    from: u64,
    cycle: bool,
    frames: usize,
) -> Result<usize> {
    let rig = d.rig();
    let p = Playback::on(&rig, s, from, cycle, None, Default::default())?;
    d.run(frames);
    assert_eq!(p.stats.underruns.load(Relaxed), 0);
    assert_eq!(d.bench().allocated, 0, "a callback allocates");
    Ok(zero(&p))
}
/// Where the pulses of a clock belong, by the tempo map alone.
fn belong(s: &Session, step: f64, from: u64, until: u64) -> Vec<u64> {
    let map = s.sections();
    let all = (0..).map(|n| tempo::frame(&map, n as f64 * step));
    all.skip_while(|f| *f < from)
        .take_while(|f| *f < until)
        .collect()
}

#[test]
fn a_clock_is_on_the_beat_at_every_rate() -> Result<()> {
    for (rate, step, block) in [
        (vec![("Pulses", 1.)], 1., 256),
        (vec![("Pulses", 24.), ("Length", 1.)], 1. / 24., 96),
        (vec![("Pulses", 48.), ("Length", 0.5)], 1. / 48., 333),
        (vec![("Rate by", 1.), ("Note", 5.)], 2. / 3., 128),
    ] {
        let mut all = rate.clone();
        all.extend([("Clock to", to(4)), ("Run to", to(5)), ("Reset to", to(6))]);
        let mut s = song(vec![guide(
            120_000,
            6_000,
            vec![made(Kind::VoltClock, 1, &all)],
        )]);
        s.set_tempo_map(
            &[Point {
                at: 0,
                bpm: Bpm::near(133.7),
                ramp: false,
            }],
            &[COMMON],
        )?;
        let d = taped(8, 2, block);
        d.bench().late_out = 700;
        let from = 10_001;
        let at = heard(&d, &s, from, false, 60_000)?;
        let clock = wire(&d, 4);
        let end = clock.len() as u64 - at as u64 + from;
        let want = belong(&s, step, from, end - 200);
        let got: Vec<u64> = starts(&clock)
            .iter()
            .map(|n| (n - at) as u64 + from)
            .collect();
        assert_eq!(got[..want.len()], want[..], "{rate:?}");
        assert!(want.len() > 1);
        // At half of the full range, as it comes.
        assert!(clock.iter().all(|x| *x == 0. || *x == 0.5));
        // The gate is up from the first frame of the song on.
        let run = wire(&d, 5);
        assert!(run[..at].iter().all(|x| *x == 0.));
        assert!(run[at..].iter().all(|x| *x == 0.5));
        assert_eq!(starts(&wire(&d, 6)), [at]);
        // The mix is where it was, and hears nothing of it.
        let mix = pair(&d, 0);
        assert!((0..mix.len() - at).all(|i| {
            let n = i as u64 + from;
            mix[at + i][0] == if n.is_multiple_of(6_000) { 0.5 } else { 0. }
        }));
        assert!(quiet(&pair(&d, 2)));
    }
    Ok(())
}

#[test]
fn a_clock_swings_and_can_come_sooner_or_later() -> Result<()> {
    for (offset, moved) in [(0., 0i64), (-12.5, -600), (3.1, 149)] {
        let all = [
            ("Pulses", 4.),
            ("Swing", 0.65),
            ("Length", 2.),
            ("Clock to", to(3)),
            ("Offset", offset),
        ];
        let s = song(vec![guide(
            90_000,
            6_000,
            vec![made(Kind::VoltClock, 1, &all)],
        )]);
        let d = taped(4, 2, 256);
        let at = heard(&d, &s, 0, false, 80_000)?;
        // Pairs of sixteenths of 6000 frames at 120, the second one late.
        let want: Vec<i64> = (0..12)
            .map(|n| n / 2 * 12_000 + n % 2 * 7_800 + moved + at as i64)
            .collect();
        let got: Vec<i64> = starts(&wire(&d, 3)).iter().map(|n| *n as i64).collect();
        assert_eq!(got[..12], want[..], "{offset}");
        let mix = pair(&d, 0);
        assert_eq!((mix[at][0], mix[at + 6_000][0]), (0.5, 0.5));
        assert_eq!(pulses(&wire(&d, 3))[1].1, 96);
    }
    Ok(())
}

#[test]
fn a_clock_follows_ramps_loops_and_jumps() -> Result<()> {
    let all = [
        ("Pulses", 12.),
        ("Length", 1.),
        ("Reset at", 1.),
        ("Clock to", to(2)),
        ("Reset to", to(3)),
    ];
    let mut s = song(vec![guide(
        400_000,
        48_000,
        vec![made(Kind::VoltClock, 1, &all)],
    )]);
    let point = |beat: u64, bpm: f64, ramp: bool| Point {
        at: beat * tempo::QUARTER,
        bpm: Bpm::near(bpm),
        ramp,
    };
    s.set_tempo_map(
        &[
            point(0, 90., true),
            point(3, 171.3, false),
            point(5, 60., true),
            point(8, 140., false),
        ],
        &[COMMON],
    )?;
    let map = s.sections();
    assert!(map.iter().any(|x| !x.steady()));
    let d = taped(4, 2, 256);
    let at = heard(&d, &s, 0, false, 200_000)?;
    let want = belong(&s, 1. / 12., 0, 190_000);
    let got: Vec<u64> = starts(&wire(&d, 2))
        .iter()
        .map(|n| (n - at) as u64)
        .collect();
    assert_eq!(got[..want.len()], want[..]);

    // The same in a loop from the middle of one ramp into another. It begins
    // ahead of the loop, and every lap has the pulses of its own places.
    s.cycle = Some((tempo::frame(&map, 2.5), tempo::frame(&map, 6.25)));
    let (a, b) = s.cycle_range();
    let start = a - 7_000;
    let d = taped(4, 2, 192);
    let at = heard(&d, &s, start, true, 330_000)?;
    let mut want = vec![];
    let mut base = at as u64;
    let mut laps = vec![base];
    let mut from = start;
    while base < 320_000 {
        let lap = belong(&s, 1. / 12., from, b);
        want.extend(lap.iter().map(|f| f - from + base));
        base += b - from;
        from = a;
        laps.push(base);
    }
    want.retain(|f| *f < 320_000);
    laps.retain(|f| *f < 320_000);
    let got: Vec<u64> = starts(&wire(&d, 2)).iter().map(|n| *n as u64).collect();
    assert!(laps.len() > 2, "{laps:?}");
    assert_eq!(got[..want.len()], want[..]);
    let resets: Vec<u64> = starts(&wire(&d, 3)).iter().map(|n| *n as u64).collect();
    assert_eq!(resets[..laps.len()], laps[..]);
    Ok(())
}

#[test]
fn a_clock_behind_late_devices_and_on_a_bus_is_in_time() -> Result<()> {
    let clock = |id, c| {
        made(
            Kind::VoltClock,
            id,
            &[("Pulses", 4.), ("Length", 1.), ("Clock to", to(c))],
        )
    };
    let late = |id| made(Kind::TruePeak, id, &[]);
    let mut a = guide(
        120_000,
        6_000,
        vec![late(1), clock(2, 4), late(3), clock(4, 5)],
    );
    let b = guide(120_000, 6_000, vec![clock(1, 6)]);
    a.lane.routing.output = Output::Bus(1);
    let mut s = song(vec![a, b]);
    s.routing.buses.push(Bus {
        id: 1,
        effects: chain(vec![late(1), clock(2, 7)]),
        ..Default::default()
    });
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 100_000)?;
    let want: Vec<usize> = (0..15).map(|n| at + n * 6_000).collect();
    for c in 4..8 {
        assert_eq!(starts(&wire(&d, c))[..15], want[..], "{c}");
    }
    // All of them line up with what is heard.
    let mix = pair(&d, 0);
    let clicks: Vec<usize> = (0..at + 90_000).filter(|i| mix[*i][0] > 0.4).collect();
    assert_eq!(clicks[..15], want[..]);
    Ok(())
}

#[test]
fn no_voltage_goes_where_anything_is_heard() -> Result<()> {
    let clock = |id, c| made(Kind::VoltClock, id, &[("Clock to", to(c))]);
    let other = track("Out", 60_000, |n| noise(n as usize) / 2.);
    let mut s = song(vec![
        guide(60_000, 6_000, vec![clock(1, 0), clock(2, 5), clock(3, 5)]),
        other,
    ]);
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 30_000)?;
    // The speakers have the mix alone, and one clock is not laid over another.
    let want = mix(&s)?;
    assert_eq!(pair(&d, 0)[at..at + 20_000], want[..20_000]);
    assert!(wire(&d, 5).iter().all(|x| *x == 0. || *x == 0.5));
    // A track that plays there has the channel.
    s.tracks[1].lane.routing.output = Output::Port(Pair(4));
    let d = taped(8, 2, 256);
    let at = heard(&d, &s, 0, false, 30_000)?;
    let own = wire(&d, 5);
    assert!((0..20_000).all(|n| own[at + n] == -noise(n) / 4.));
    // Headphones that are turned on while it plays take it over as well.
    s.tracks[1].lane.routing.output = Output::Master;
    let d = taped(8, 2, 256);
    let rig = d.rig();
    let p = play(&rig, &s)?;
    d.run(20_000);
    let mut section = Section::default();
    section.phones.on = true;
    rig.wire(section);
    d.run(30_000);
    let all = pair(&d, 4);
    let main = pair(&d, 0);
    assert!(starts(&wire(&d, 5)).len() > 1);
    let last = all.len() - 15_000;
    assert_eq!(all[last..], main[last..]);
    drop(p);
    Ok(())
}

#[test]
fn a_clock_goes_on_through_an_edit_and_ends_when_it_is_switched_off() -> Result<()> {
    let clock = made(
        Kind::VoltClock,
        1,
        &[
            ("Pulses", 8.),
            ("Length", 20.),
            ("Clock to", to(3)),
            ("Run to", to(2)),
            ("Reset to", to(1)),
        ],
    );
    let mut s = song(vec![guide(300_000, 6_000, vec![clock])]);
    s.tracks[0].lane.routing.output = Output::Port(Pair(4));
    let d = taped(6, 2, 256);
    let mut section = Section::default();
    section.main.jack = Pair(4);
    let rig = d.rig();
    rig.wire(section);
    let p = play(&rig, &s)?;
    d.run(30_100);
    // Another device behind it: the whole chain is made again.
    let mut gain = Module::new(Kind::Gain);
    gain.id = 2;
    s.tracks[0].lane.sound.modules.push(gain);
    assert!(p.replace_graph(&s, false)?);
    d.run(60_000);
    let at = zero(&p);
    let want: Vec<(usize, usize)> = (0..28).map(|n| (at + n * 3_000, 960)).collect();
    assert_eq!(pulses(&wire(&d, 3))[..28], want[..]);
    assert_eq!(starts(&wire(&d, 2)), [at]);
    assert_eq!(starts(&wire(&d, 1)), [at]);
    // Without its connectors nothing can go on as it was, and what plays then
    // sends nothing.
    s.tracks[0].lane.sound.modules[0].off = true;
    assert!(!p.replace_graph(&s, false)?);
    drop(p);
    let from = wire(&d, 3).len();
    let p = play(&rig, &s)?;
    d.run(20_000);
    for c in 1..4 {
        assert!(wire(&d, c)[from + 512..].iter().all(|x| *x == 0.), "{c}");
    }
    drop(p);
    // It never keeps an export from running.
    s.tracks[0].lane.sound.modules[0].off = false;
    assert!(bay::needs(&s).is_empty());
    let dir = tempdir()?;
    export(&s, &dir.path().join("mix.wav"))?;
    Ok(())
}

#[test]
fn a_clock_sends_the_same_on_every_number_of_threads() -> Result<()> {
    let clock = |id, c| {
        made(
            Kind::VoltClock,
            id,
            &[("Pulses", 24.), ("Swing", 0.6), ("Clock to", to(c))],
        )
    };
    let all = (0..4u8).map(|i| {
        let mut t = guide(60_000, 1_000, vec![clock(1, 2 + i)]);
        t.lane.name = format!("T{i}");
        t
    });
    let s = song(all.collect());
    let mut first: Option<Vec<f32>> = None;
    for threads in [1, 2, 3, 4, 8] {
        let d = taped(6, 2, 256);
        let rig = d.rig();
        pool::FORCED.set(threads);
        let p = play(&rig, &s)?;
        d.run(50_000);
        let at = zero(&p) * 6;
        let tape = d.bench().tape.clone().unwrap()[at..at + 40_000 * 6].to_vec();
        match &first {
            None => first = Some(tape),
            Some(want) => assert!(*want == tape, "{threads}"),
        }
    }
    pool::FORCED.set(0);
    Ok(())
}
