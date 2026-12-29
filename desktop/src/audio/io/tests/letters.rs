// SPDX-License-Identifier: GPL-3.0-or-later
//! What devices in the chains write for MIDI ports: which bytes, and on which
//! frame of the performance. Whether they are sent is up to the editor's side.
use super::{volts::*, *};
use crate::{
    audio::{
        automation::{Curve, Param, Point, Shape},
        midiout::letters::{rank, Letter, Seat, Why},
    },
    session::tempo::{self, Meter},
    session::Bpm,
};
use sound::Kind;

const HALT: &[u8] = &[0xfc];
const TICK: &[u8] = &[0xf8];

/// Everything that was written while so many frames were played.
fn written(
    d: &Double,
    s: &Session,
    from: u64,
    cycle: bool,
    frames: usize,
) -> Result<Vec<(Seat, Letter)>> {
    let rig = d.rig();
    let p = Playback::on(&rig, s, from, cycle, None, Default::default())?;
    d.run(frames);
    assert_eq!(p.stats.underruns.load(Relaxed), 0);
    Ok(p.clock().board.letters())
}
/// The frames of those with these bytes.
fn frames(all: &[(Seat, Letter)], bytes: &[u8]) -> Vec<i64> {
    let same = all.iter().filter(|x| x.1.bytes.get() == bytes);
    same.map(|x| x.1.at).collect()
}
fn belong(s: &Session, rate: u32, from: u64, until: u64) -> Vec<i64> {
    let map = s.sections();
    let all = (0..).map(|n| tempo::frame(&map, n as f64 / rate as f64));
    all.skip_while(|f| *f < from)
        .take_while(|f| *f < until)
        .map(|f| f as i64)
        .collect()
}
fn ramps(s: &mut Session) -> Result<()> {
    let point = |beat: u64, bpm: f64, ramp: bool| tempo::Point {
        at: beat * tempo::QUARTER,
        bpm: Bpm::near(bpm),
        ramp,
    };
    let common = Meter {
        at: 0,
        over: 4,
        under: 4,
    };
    let all = [
        point(0, 90., true),
        point(3, 171.3, false),
        point(5, 60., true),
        point(8, 140., false),
    ];
    s.set_tempo_map(&all, &[common])?;
    Ok(())
}

#[test]
fn a_midi_clock_ticks_on_the_frames_of_the_tempo_map() -> Result<()> {
    for (choice, rate, offset, late) in [
        (2., 24, 0., false),
        (0., 6, 0., false),
        (4., 96, 3., true),
        (3., 48, -20., true),
    ] {
        let clock = made(Kind::MidiClock, 7, &[("Ticks", choice), ("Offset", offset)]);
        let mut all = vec![clock];
        if late {
            all.insert(0, made(Kind::TruePeak, 1, &[]));
            all.push(made(Kind::TruePeak, 2, &[]));
        }
        let mut s = song(vec![guide(400_000, 6_000, all)]);
        ramps(&mut s)?;
        let moved = (offset * 48.) as i64;
        // From the start, all of them, and the receiver starts with the first.
        let d = taped(2, 2, 256);
        let got = written(&d, &s, 0, false, 150_000)?;
        let ticks = frames(&got, TICK);
        let want = belong(&s, rate, 0, 140_000);
        let want: Vec<i64> = want.iter().map(|f| f + moved).collect();
        assert_eq!(ticks[..want.len()], want[..], "{rate}");
        assert_eq!(frames(&got, &[0xfa]), [moved]);
        assert!(got.iter().all(|x| x.0.module == 7));
        // From the middle it goes on with a sixteenth, and is told which. Ticks
        // ahead of that are only for one that runs already.
        let from = 50_001;
        let d = taped(2, 2, 256);
        let got = written(&d, &s, from, false, 90_000)?;
        let grid = if rate == 6 { 2 } else { 4 };
        let first = belong(&s, grid, from, 200_000)[0];
        let step = belong(&s, 4, 0, first as u64).len() as u8;
        assert_eq!(frames(&got, &[0xf2, step, 0, 0xfb]), [first + moved]);
        let hard = |x: &&(Seat, Letter)| x.1.why == Why::Tick { loose: false };
        let ticks: Vec<i64> = got.iter().filter(hard).map(|x| x.1.at).collect();
        let want = belong(&s, rate, first as u64, 120_000);
        let want: Vec<i64> = want.iter().map(|f| f + moved).collect();
        assert_eq!(ticks[..want.len()], want[..], "{rate}");
        // The mix is not moved by any of it.
        assert_eq!(frames(&got, HALT), [0i64; 0]);
    }
    Ok(())
}

#[test]
fn a_midi_clock_goes_back_with_a_loop() -> Result<()> {
    let clock = made(Kind::MidiClock, 7, &[]);
    let mut s = song(vec![guide(400_000, 6_000, vec![clock])]);
    ramps(&mut s)?;
    let map = s.sections();
    // Between two sixteenths, so that the receiver has to wait for the next.
    s.cycle = Some((tempo::frame(&map, 2.6), tempo::frame(&map, 6.1)));
    let (a, b) = s.cycle_range();
    let start = a - 7_000;
    let d = taped(2, 2, 192);
    let got = written(&d, &s, start, true, 330_000)?;
    let (mut ticks, mut halts, mut starts) = (vec![], vec![], vec![]);
    // Frames of the performance go on where the timeline goes back.
    let (mut base, mut from) = (start, start);
    while base < 300_000 {
        let first = belong(&s, 4, from, b)[0] as u64;
        let there = |f: i64| f - from as i64 + base as i64;
        ticks.extend(belong(&s, 24, first, b).into_iter().map(there));
        starts.push(there(first as i64));
        base += b - from;
        from = a;
        halts.push(base as i64);
    }
    let hard = |x: &&(Seat, Letter)| x.1.why == Why::Tick { loose: false };
    let got_ticks: Vec<i64> = got.iter().filter(hard).map(|x| x.1.at).collect();
    ticks.retain(|f| *f < 300_000);
    starts.retain(|f| *f < 300_000);
    halts.retain(|f| *f < 300_000);
    assert!(halts.len() > 1);
    assert_eq!(got_ticks[..ticks.len()], ticks[..]);
    assert_eq!(frames(&got, HALT)[..halts.len()], halts[..]);
    let begun = |x: &&(Seat, Letter)| matches!(x.1.why, Why::Begin { .. });
    let begun: Vec<i64> = got.iter().filter(begun).map(|x| x.1.at).collect();
    assert_eq!(begun[..starts.len()], starts[..]);
    Ok(())
}

#[test]
fn knobs_are_told_when_they_move_and_not_too_often() -> Result<()> {
    let send = made(
        Kind::MidiControl,
        5,
        &[
            ("Channel", 2.),
            ("At most", 50.),
            ("2 Sends", 5.),
            ("Knob 2", 0.5),
        ],
    );
    let mut t = guide(200_000, 6_000, vec![made(Kind::TruePeak, 1, &[]), send]);
    t.lane.curves = vec![Curve {
        param: Param::Module {
            module: 5,
            kind: Kind::MidiControl,
            param: 0,
        },
        label: String::new(),
        points: vec![
            Point::new(0, 0., Shape::Hold),
            Point::new(16_000, 0.5, Shape::Hold),
            Point::new(32_000, 0., Shape::Linear),
            Point::new(80_000, 1., Shape::Hold),
        ],
    }];
    let s = song(vec![t]);
    let d = taped(2, 2, 256);
    let got = written(&d, &s, 0, false, 120_000)?;
    let knob = |slot: u8| {
        let all = got.iter().filter_map(move |(_, l)| match l.why {
            Why::State { slot: n, .. } if n == slot => Some((l.at, l.bytes.get().to_vec())),
            _ => None,
        });
        all.collect::<Vec<_>>()
    };
    // Standing still, it is told once.
    assert_eq!(knob(1), [(0, vec![0xe1, 0, 64])]);
    let one = knob(0);
    assert_eq!(one[0], (0, vec![0xb1, 74, 0]));
    assert_eq!(one[1], (16_000, vec![0xb1, 74, 64]));
    assert_eq!(one[2], (32_000, vec![0xb1, 74, 0]));
    // A slide of a second has fifty of them, each where the curve is by then.
    let slide = &one[3..];
    assert!((45..=51).contains(&slide.len()), "{}", slide.len());
    for w in slide.windows(2) {
        assert!(w[1].0 - w[0].0 >= 960, "{w:?}");
    }
    for (at, bytes) in slide {
        let want = ((at - 32_000) as f32 / 48_000.).min(1.) * 127.;
        // It is dated back to where the knob left the value before.
        assert!((bytes[2] as f32 - want).abs() < 0.7, "{at} {bytes:?}");
    }
    // Where it comes to rest is always told.
    assert_eq!(slide.last().unwrap().1[2], 127);
    Ok(())
}

#[test]
fn everything_for_a_frame_has_its_rank() -> Result<()> {
    let s = song(vec![guide(
        60_000,
        6_000,
        vec![
            made(Kind::MidiControl, 1, &[]),
            made(Kind::MidiProgram, 2, &[("Program", 5.), ("Bank", 2.)]),
            made(Kind::MidiClock, 3, &[]),
            made(Kind::MidiSong, 4, &[("Song", 9.), ("Transport", 1.)]),
        ],
    )]);
    let d = taped(2, 2, 256);
    let mut got = written(&d, &s, 0, false, 20_000)?;
    // As the thread at the port has them.
    got.sort_by_key(|x| (x.1.at, x.1.rank));
    let first: Vec<_> = got.iter().take_while(|x| x.1.at == 0).collect();
    let bytes: Vec<&[u8]> = first.iter().map(|x| x.1.bytes.get()).collect();
    let want: [&[u8]; 6] = [
        &[0xf3, 8],
        &[0xfa],
        &[0xfa],
        &[0xf8],
        &[0xb0, 0, 0, 0xb0, 32, 0, 0xc0, 4],
        &[0xb0, 74, 0],
    ];
    assert_eq!(bytes, want);
    assert_eq!(first[0].1.rank, rank::SONG);
    Ok(())
}

#[test]
fn letters_are_the_same_on_every_number_of_threads() -> Result<()> {
    let mut all: Vec<Track> = (0..6u16)
        .map(|i| {
            let set = [("Ticks", (i % 5) as f32)];
            let mut t = guide(60_000, 1_000, vec![made(Kind::MidiClock, i, &set)]);
            t.lane.name = format!("T{i}");
            t
        })
        .collect();
    all[0].lane.routing.output = Output::Bus(1);
    let mut s = song(all);
    s.routing.buses.push(Bus {
        id: 1,
        effects: chain(vec![made(Kind::MidiProgram, 3, &[])]),
        ..Default::default()
    });
    let mut first: Option<Vec<(Seat, Letter)>> = None;
    for threads in [1, 2, 3, 4, 8] {
        let d = taped(2, 2, 256);
        pool::FORCED.set(threads);
        let mut got = written(&d, &s, 0, false, 40_000)?;
        got.retain(|x| x.1.at < 40_000);
        assert!(got.iter().any(|x| x.0.owner == automation::Owner::Bus(1)));
        match &first {
            None => first = Some(got),
            Some(want) => assert!(*want == got, "{threads}"),
        }
    }
    pool::FORCED.set(0);
    Ok(())
}
