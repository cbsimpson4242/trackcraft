// SPDX-License-Identifier: GPL-3.0-or-later
use super::shade::FINE;
use super::{
    tests::{drive, events, keys, pairs, play, Plain},
    *,
};
use crate::session::expression::{Lane, Point, LIFE};
use Kind::*;

const ONE: [Plain; 1] = [(0, 960, 60, 100)];
fn new(kind: Kind) -> Device {
    Device::new(kind)
}
fn attacks(chain: &[Device], notes: &[Plain], end: i64) -> Vec<Event> {
    let mut out = drive(chain, events(notes, true), end, 100 * SUB);
    out.retain(|e| e.act == Act::On);
    out
}
fn pitch(e: &Event, ms: f64) -> f32 {
    // Of the finished expression, at 120 beats a minute.
    let (x, glide) = e.shaded();
    let t = ms * unit(120.into()) / glide as f64;
    e.key as f32 + x.at(Lane::Pitch, t) / 100.
}

#[test]
fn a_bend_starts_away_from_the_note_and_arrives_in_time() {
    let d = new(Bend).with(0, -12).with(3, 100).with(6, 50);
    let e = attacks(std::slice::from_ref(&d), &ONE, 960)[0];
    for (ms, want) in [(0., 48.), (50., 48.), (100., 54.), (150., 60.), (900., 60.)] {
        assert!(
            (pitch(&e, ms) - want).abs() < 0.02,
            "{ms} {}",
            pitch(&e, ms)
        );
        // Live keys follow the same line without a curve.
        let live = 60. + e.shade.at(ms * unit(120.into())) / 100.;
        assert!((live - want).abs() < 0.02);
    }
    // Bent early or late, in beats, and by cents.
    let shape = |curve| {
        let d = new(Bend).with(0, 0).with(1, 100).with(2, 1).with(5, curve);
        let e = attacks(&[d], &ONE, 960)[0];
        // Half a sixteenth is 62.5 ms.
        assert!((pitch(&e, 0.) - 61.).abs() < 0.02 && (pitch(&e, 125.) - 60.).abs() < 0.02);
        pitch(&e, 62.5)
    };
    assert!((shape(0) - 60.5).abs() < 0.02);
    assert!(shape(80) > 60.8 && shape(-80) < 60.21);
    // An echo bends like its note, and lengths do not stretch the bend.
    let chain = [d, new(Echo).with(0, 2), new(Length)];
    for e in attacks(&chain, &ONE, 960) {
        assert!((pitch(&e, 100.) - 54.).abs() < 0.02);
    }
}

#[test]
fn bends_join_what_a_note_does_already() {
    let d = new(Bend).with(0, 12).with(3, 250);
    let mut input = events(&ONE, true);
    let mut x = Expression {
        cents: 50,
        timbre: 30,
        ..Expression::default()
    };
    // A curve over the whole note: up by two semitones in one second.
    x.draw(Lane::Pressure, vec![(0, 0), (u16::MAX, 1000)]);
    x.draw(Lane::Pitch, vec![(0, 0), (u16::MAX, 200)]);
    input[0].expression = x;
    let out = drive(&[d], input, 960, 100 * SUB);
    let (x, glide) = out[0].shaded();
    assert_eq!(glide as Time, 960 * SUB, "the other curves keep their time");
    let at = |lane, ms: f64| x.at(lane, ms / 1000.);
    assert!((at(Lane::Pitch, 0.) - 1200.).abs() < 1.);
    assert!((at(Lane::Pitch, 125.) - 625.).abs() < 1.5);
    assert!((at(Lane::Pitch, 500.) - 100.).abs() < 1.);
    assert!((at(Lane::Pressure, 500.) - 500.).abs() < 1.);
    assert_eq!(x.at(Lane::Timbre, 0.5), 300.);
}

#[test]
fn a_dropped_note_bounces_closer_and_softer() {
    let long = [(0, 4000, 60, 100)];
    let d = new(Bounce).with(1, 11).with(3, 50).with(5, 60).with(7, 50);
    // Gaps of 480, 240, 120 and 60 ticks. The next one would last 31 ms.
    let out = play(std::slice::from_ref(&d), &long, 4000);
    assert_eq!(
        out,
        [
            (0, 240, 60, 100),
            (480, 600, 60, 50),
            (720, 780, 60, 25),
            (840, 870, 60, 13),
            (900, 915, 60, 6)
        ]
    );
    // The key stops it, or not.
    let short = [(0, 600, 60, 100)];
    assert_eq!(play(std::slice::from_ref(&d), &short, 700).len(), 2);
    let out = play(&[d.clone().with(9, 1)], &short, 700);
    assert_eq!(out.len(), 5);
    assert_eq!(out.last(), Some(&(900, 915, 60, 6)));
    // It comes to rest under the key.
    let rest = play(&[d.clone().with(10, 1)], &long, 4000);
    assert_eq!(rest.last(), Some(&(900, 4000, 60, 6)));
    // Nothing is lost with every strike as loud, and soft notes fall lower.
    let even = play(&[d.clone().with(4, 0)], &long, 4000);
    assert!(even.iter().all(|n| n.3 == 100));
    let soft = [(0, 4000, 60, 64)];
    let low = play(&[d.with(8, 100)], &soft, 4000);
    assert_eq!(low[1].0, (480. * 64. / 127.) as i64);
    // The page shows the same list.
    let list = hits(&new(Bounce).with(1, 11), 120);
    assert!(list
        .windows(2)
        .all(|w| w[1].gap <= w[0].gap && w[1].level < w[0].level));
}

#[test]
fn a_ball_sounds_where_it_meets_the_walls() {
    // Straight across: a wall every crossing, left and right in turn.
    let d = new(Reflect)
        .with(0, 4)
        .with(1, 0)
        .with(2, 11)
        .with(4, 0)
        .with(8, 0)
        .with(9, 100)
        .with(11, 50);
    let long = [(0, 4000, 60, 100)];
    let out = play(std::slice::from_ref(&d), &long, 4000);
    let at: Vec<_> = out.iter().map(|n| n.0).collect();
    assert_eq!(at, [0, 240, 720, 1200, 1680]);
    let all = attacks(std::slice::from_ref(&d), &long, 4000);
    let pan = |e: &Event| e.shaded().0.at(Lane::Pan, 0.5) / 10.;
    assert_eq!(
        all.iter().map(pan).collect::<Vec<_>>(),
        [0., 100., -100., 100., -100.]
    );
    // Along the diagonal of a square it meets both walls at once, and the
    // pitch goes with the depth of the room.
    let d = d.with(4, 45).with(10, 12);
    let all = attacks(std::slice::from_ref(&d), &long, 4000);
    let keys: Vec<_> = all.iter().map(|e| e.key).collect();
    assert_eq!(keys, [60, 72, 48, 72, 48]);
    // It loses speed and strength.
    let d = d.with(7, 50).with(8, 50).with(0, 3);
    let out = play(&[d.clone().with(13, 1)], &[(0, 10, 60, 100)], 20);
    let step = (240. * 2f64.sqrt()) as i64;
    assert!(
        (out[1].0 - step).abs() <= 1 && (out[2].0 - step * 5).abs() <= 4,
        "{out:?}"
    );
    assert_eq!(
        out.iter().map(|n| n.3).collect::<Vec<_>>(),
        [100, 50, 25, 13]
    );
    // The played note can be left out, and every ball stays in its room.
    let out = play(&[d.with(12, 1).with(13, 1)], &long, 4000);
    assert_eq!(out.len(), 3);
    for angle in (0..72).map(|a| a * 5) {
        for deep in [25, 100, 275, 400] {
            let d = new(Reflect).with(0, 64).with(2, 0).with(4, angle);
            let list = hits(&d.with(5, deep).with(6, 35), 120);
            assert_eq!(list.len(), 65);
            for h in &list[1..] {
                let (x, y) = h.place;
                assert!(x.abs() <= 1. && y.abs() <= 1. && h.gap.is_finite());
                assert!(x.abs().max(y.abs()) > 0.9999, "{angle} {deep} {h:?}");
            }
            assert!(list.windows(2).all(|w| w[1].at >= w[0].at));
        }
    }
}

#[test]
fn late_notes_go_to_the_grid() {
    let notes = [
        (7, 100, 60, 100),
        (115, 200, 62, 100),
        (170, 300, 64, 100),
        (190, 250, 65, 100),
    ];
    // Without looking ahead: to the next step, by all or half of the way.
    let next = new(Quantize).with(3, 1);
    let at = |d: Device| -> Vec<_> { play(&[d], &notes, 960).iter().map(|n| n.0).collect() };
    assert_eq!(at(next.clone()), [120, 120, 240, 240]);
    assert_eq!(at(next.clone().with(1, 50)), [63, 117, 205, 215]);
    // What is only just late plays at once, and lengths stay.
    let out = play(&[next.with(4, 10)], &notes, 960);
    assert_eq!(out[0], (7, 100, 60, 100));
    assert_eq!(out[1], (120, 205, 62, 100));
    // To the nearest step, all of it half a step late.
    let near = new(Quantize);
    assert_eq!(wait(&near), 60 * SUB);
    assert_eq!(at(near.clone()), [60, 180, 180, 300]);
    let swung = near.clone().with(2, 50);
    assert_eq!(wait(&swung), 90 * SUB);
    // Steps at 0, 180 and 240.
    assert_eq!(at(swung), [90, 270, 270, 270]);
    // Ends on the grid as well.
    let out = play(&[near.with(5, 1)], &notes, 960);
    assert_eq!(out[0], (60, 180, 60, 100));
    assert_eq!(out[1], (180, 300, 62, 100));
    fn wait(d: &Device) -> Time {
        Chain(vec![d.clone()]).wait()
    }
}

#[test]
fn a_song_makes_up_for_notes_that_wait() {
    let mut seq = Sequence::new(120, 2);
    seq.notes = [(130u32, 60u8), (470, 62), (950, 64), (1910, 65)]
        .map(|(tick, key)| Note {
            tick,
            key,
            len: 100,
            velocity: 100,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    let sections: Arc<[Section]> = Arc::new([]);
    let at = |fx: Vec<Device>, close: Option<u64>, block: u64| {
        let mut seq = seq.clone();
        seq.fx = Chain(fx);
        let plan = Plan::new(&seq, 0, Play::default(), sections.clone());
        let mut pass = plan.pass(Span {
            start: 0,
            from: 0,
            to: 192_000,
            cycle: 0,
            straight: false,
            song: Song::default(),
            pass: 0,
            spot: Default::default(),
            grid: Default::default(),
        });
        let mut out = vec![];
        let mut now = 0;
        while now < 300_000 {
            now += block;
            if let Some(c) = close.filter(|c| now > *c && now - block <= *c) {
                pass.advance(c, |c| out.push(c));
                pass.close(c);
            }
            pass.advance(now, |c| out.push(c));
        }
        assert!(pass.done());
        let on = out.iter().filter(|c| c.on);
        let on: Vec<_> = on.map(|c| (c.frame / 50, c.key)).collect();
        let off = out.iter().filter(|c| !c.on).count();
        assert_eq!(on.len(), off, "every note ends");
        on
    };
    // Exactly on the sixteenths, early ones as well as late ones.
    let near = vec![new(Quantize)];
    let want = [(120, 60), (480, 62), (960, 64), (1920, 65)];
    for block in [64, 512, 7001] {
        assert_eq!(at(near.clone(), None, block), want);
    }
    // A step player behind it still finds the grid of the song.
    let chain = vec![new(Quantize), new(StepPlayer).with(steps::START, 1)];
    let on = at(chain, None, 512);
    assert!(on.iter().all(|n| n.0 % 120 == 0), "{on:?}");
    // Stopped in the middle, notes that had been looked at do not come.
    for close in [945 * 50 + 10, 957 * 50] {
        let on = at(near.clone(), Some(close), 512);
        assert_eq!(
            on,
            if close < 950 * 50 {
                &want[..2]
            } else {
                &want[..3]
            },
            "{close}"
        );
    }
}

#[test]
fn held_notes_run_through_the_steps() {
    let held = [(0, 1920, 60, 100), (0, 1920, 64, 100)];
    let mut d = new(StepPlayer).with(steps::LENGTH, 4).with(steps::GATE, 50);
    for (s, (pitch, velocity)) in
        d.pattern()
            .iter_mut()
            .zip([(0, 100), (12, 50), (0, 0), (-5, 100)])
    {
        (s.pitch, s.velocity) = (pitch, velocity);
    }
    let out = play(std::slice::from_ref(&d), &held, 1920);
    assert_eq!(
        out[..7],
        [
            (0, 60, 60, 100),
            (0, 60, 64, 100),
            (120, 180, 72, 50),
            (120, 180, 76, 50),
            (360, 420, 55, 100),
            (360, 420, 59, 100),
            (480, 540, 60, 100)
        ]
    );
    let one = &held[..1];
    let line = |way| keys(&play(&[d.clone().with(steps::WAY, way)], one, 1920));
    assert_eq!(line(1)[..6], [55, 72, 60, 55, 72, 60]);
    assert_eq!(line(2)[..6], [60, 72, 55, 72, 60, 72]);
    for way in [3, 4] {
        assert_eq!(line(way), line(way));
        assert!(line(way).iter().all(|k| [60, 72, 55].contains(k)));
    }
    let play_of = |p| {
        let out = play(&[d.clone().with(steps::PLAY, p)], &held, 1920);
        keys(&out[..3])
    };
    assert_eq!(play_of(1), [60, 72, 55]);
    assert_eq!(play_of(2), [64, 76, 59]);
    assert_eq!(play_of(3), [60, 76, 59]);
    // Sixty-four steps, some of which play now and then.
    let mut d = new(StepPlayer).with(steps::LENGTH, 64).with(0, 0);
    assert_eq!(d.pattern().len(), 64);
    d.pattern()[63].pitch = 24;
    d.pattern()[1].chance = 0;
    d.pattern()[2].chance = 50;
    let long = [(0, 30 * 64 * 20, 60, 100)];
    let out = play(&[d], &long, 30 * 64 * 20);
    let step = |i: i64| out.iter().filter(|n| n.0 / 30 % 64 == i).count();
    assert_eq!((step(0), step(1), step(63)), (20, 0, 20));
    assert!((4..17).contains(&step(2)), "{}", step(2));
    assert!(out.iter().all(|n| (n.2 == 84) == (n.0 / 30 % 64 == 63)));
}

#[test]
fn notes_find_the_chord_and_the_map() {
    let run: Vec<Plain> = (60..=71)
        .map(|k| (k as i64 * 10, k as i64 * 10 + 5, k, 90))
        .collect();
    // The chord comes on another MIDI channel of the same track.
    let chord = |fits: &[Device], names: &[u8]| {
        let mut input = events(&run, true);
        for (i, key) in names.iter().enumerate() {
            let on = Event {
                channel: 15,
                ..Event::on(0, 900 + i as u64, *key, 80, 0)
            };
            input.extend([on, Event::off(5000 * SUB, 900 + i as u64)]);
        }
        input.sort_unstable();
        keys(&pairs(&drive(fits, input, 6000, 100 * SUB)))
    };
    let d = new(ChordFit).with(0, 1);
    let c = [48, 52, 55];
    assert_eq!(
        chord(std::slice::from_ref(&d), &c),
        [60, 60, 60, 64, 64, 64, 67, 67, 67, 67, 72, 72]
    );
    assert_eq!(
        chord(&[d.clone().with(3, 1)], &c),
        [60, 64, 64, 64, 64, 67, 67, 67, 72, 72, 72, 72]
    );
    assert_eq!(chord(&[d.clone().with(3, 2)], &c)[1..4], [60, 60, 60]);
    // Without any chord yet.
    assert_eq!(chord(std::slice::from_ref(&d), &[]).len(), 12);
    assert_eq!(chord(&[d.with(4, 2)], &[]).len(), 0);

    // The map: C sharp to D, E down to D flat, B to C above, and no A.
    let d = new(NoteMap).with(1, 2).with(4, 1).with(11, 0).with(9, 12);
    let out = keys(&play(std::slice::from_ref(&d), &run, 2000));
    assert_eq!(out, [60, 62, 62, 63, 61, 65, 66, 67, 68, 70, 72]);
    let out = keys(&play(&[d.with(12, 1)], &run, 2000));
    assert_eq!(out.last(), Some(&60));
}

#[test]
fn tunings_have_their_known_values() {
    // Cents above the root, from the usual tables.
    let table: [(usize, [f64; 12]); 5] = [
        (0, std::array::from_fn(|i| i as f64 * 100.)),
        (
            1,
            [
                0., 111.73, 203.91, 315.64, 386.31, 498.04, 590.22, 701.96, 813.69, 884.36, 996.09,
                1088.27,
            ],
        ),
        (
            2,
            [
                0., 113.69, 203.91, 294.13, 407.82, 498.04, 611.73, 701.96, 815.64, 905.87, 996.09,
                1109.78,
            ],
        ),
        (
            3,
            [
                0., 76.05, 193.16, 310.26, 386.31, 503.42, 579.47, 696.58, 772.63, 889.74, 1006.84,
                1082.89,
            ],
        ),
        (
            4,
            [
                0., 90.22, 192.18, 294.13, 390.22, 498.04, 588.27, 696.09, 792.18, 888.27, 996.09,
                1092.18,
            ],
        ),
    ];
    for (which, want) in table {
        let d = new(Retune).with(0, which as i16);
        for (i, want) in want.into_iter().enumerate() {
            let got = (pitch_of(&d, 60 + i as u8) - 6_000_000) as f64 / 1000.;
            assert!(
                (got - want).abs() < 0.01,
                "{} {i}: {got} {want}",
                TUNINGS[which]
            );
            // The same in every octave.
            assert_eq!(
                pitch_of(&d, 24 + i as u8) + 4_800_000,
                pitch_of(&d, 72 + i as u8)
            );
        }
    }
    // Another root moves the pattern, half the amount halves it.
    let d = new(Retune).with(0, 3).with(1, 9);
    assert_eq!(pitch_of(&d, 57), 5_700_000);
    assert_eq!(pitch_of(&d, 61) - 5_700_000, 386_314);
    let half = pitch_of(&d.clone().with(2, 50), 61) - 6_100_000;
    assert!((half + 6843).abs() <= 1, "{half}");
    // Quarter tones: twenty-four keys to the octave.
    let d = new(Retune).with(0, 5);
    assert_eq!(pitch_of(&d, 61), 6_050_000);
    assert_eq!(pitch_of(&d, 84), 7_200_000);
    let e = attacks(std::slice::from_ref(&d), &[(0, 99, 84, 90)], 99)[0];
    assert_eq!((e.key, e.shaded().0.at(Lane::Pitch, 0.5)), (72, 0.));
    // Neighbours a quarter tone apart get keys of their own.
    let two = [(0, 99, 61, 90), (0, 99, 62, 90), (0, 99, 60, 90)];
    let all = attacks(&[d], &two, 99);
    let mut keys: Vec<_> = all.iter().map(|e| e.key).collect();
    let mut sounds: Vec<_> = all.iter().map(|e| pitch(e, 1.)).collect();
    sounds.sort_by(f32::total_cmp);
    assert_eq!(sounds, [60., 60.5, 61.]);
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 3);
}

#[test]
fn a_tuning_is_heard_as_the_pitch_of_the_note() {
    let d = new(Retune)
        .with(0, OWN as i16)
        .with(NOTES, -137)
        .with(3, 20);
    let e = attacks(&[d], &ONE, 960)[0];
    // Notes keep whole cents.
    assert_eq!(e.shade.cents, -12);
    let (x, _) = e.shaded();
    // As a curve, which plug-ins hear, and not as the older tuning.
    assert!(x.curves.line(Lane::Pitch).is_some() && x.cents == 0);
    assert_eq!(x.at(Lane::Pitch, 0.3), -12.);
}

#[test]
fn scale_files_are_read_and_bad_ones_refused() -> Result<()> {
    let text = "! bp.scl\n!\nThirteen steps of a twelfth\n 3\r\n!\n 146.304\n 5/4 pure\n 3\n";
    let s = ScaleFile::from_scl(text.as_bytes())?;
    assert_eq!(s.name, "Thirteen steps of a twelfth");
    assert_eq!(s.steps, [146_304, 386_314, 1_901_955]);
    let mut d = new(Retune).with(0, FILE as i16);
    d.scale = Some(s);
    assert!(Chain(vec![d.clone()]).valid());
    let at = |key| pitch_of(&d, key) - 6_000_000;
    assert_eq!(
        (at(60), at(61), at(62), at(63)),
        (0, 146_304, 386_314, 1_901_955)
    );
    assert_eq!(at(58), 146_304 - 1_901_955);
    let back = Chain::from_json(&Chain(vec![d.clone()]).to_json()?)?;
    assert_eq!(back.0[0], d);
    // A scale belongs to a tuning only.
    d.kind = Echo;
    d.values.truncate(2);
    d.values.fill(1);
    assert!(!Chain(vec![d]).valid());
    for bad in [
        "",
        "name",
        "name\nmany\n",
        "name\n0\n",
        "name\n999\n",
        "name\n2\n3/2\n",
        "name\n1\n0/1\n",
        "name\n1\n2/0\n",
        "name\n1\n-5.\n",
        "name\n1\nNaN.\n",
        "name\n1\n1e99.0\n",
        "name\n1\nx\n",
        "name\n1\n1/1\n",
    ] {
        assert!(ScaleFile::from_scl(bad.as_bytes()).is_err(), "{bad:?}");
    }
    assert!(ScaleFile::from_scl(&[0xff; 100]).is_err());
    assert!(ScaleFile::from_scl(&vec![b' '; 1 << 17]).is_err());
    Ok(())
}

#[test]
fn notes_come_later_and_again() {
    let d = new(Delay).with(3, 2).with(4, 50);
    let one = [(0, 100, 60, 100)];
    assert_eq!(
        play(std::slice::from_ref(&d), &one, 200),
        [(240, 340, 60, 100), (480, 580, 60, 50), (720, 820, 60, 25)]
    );
    // In milliseconds, with the note itself, and with ends that do not wait.
    let ms = new(Delay).with(0, 1).with(2, 50).with(6, 1);
    assert_eq!(
        play(std::slice::from_ref(&ms), &one, 200),
        [(0, 100, 60, 100), (48, 148, 60, 100)]
    );
    let early = ms.with(6, 0).with(5, 1);
    assert_eq!(
        play(std::slice::from_ref(&early), &one, 200),
        [(48, 100, 60, 100)]
    );
    // One that is over before it begins still begins and ends.
    let short = play(&[early], &[(0, 9, 60, 100)], 200);
    assert_eq!((short.len(), short[0].0), (1, 48));
}

#[test]
fn channels_pass_block_and_change() {
    let input = |_: ()| -> Vec<Event> {
        let mut all = events(&[(0, 9, 60, 90), (1, 9, 62, 90), (2, 9, 64, 90)], true);
        for (i, e) in all.iter_mut().enumerate() {
            e.channel = (i / 2) as u8;
        }
        all
    };
    let on = |chain: &[Device]| -> Vec<(u8, u8)> {
        let out = drive(chain, input(()), 20, SUB);
        let off = out.iter().filter(|e| e.act == Act::Off).count();
        assert_eq!(off, 3);
        out.iter()
            .filter(|e| e.act == Act::On)
            .map(|e| (e.channel, e.key))
            .collect()
    };
    let shut = new(ChannelFilter).with(1, 0);
    assert_eq!(on(std::slice::from_ref(&shut)), [(0, 60), (2, 64)]);
    let all = new(ChannelMap).with(1, 10);
    assert_eq!(on(&[all]), [(9, 60), (9, 62), (9, 64)]);
    let one = new(ChannelMap).with(0, 3).with(1, 2);
    assert_eq!(on(std::slice::from_ref(&one)), [(0, 60), (1, 62), (1, 64)]);
    assert_eq!(on(&[one, shut]), [(0, 60)]);
}

/// Everything at once, with settings from all over their ranges, in blocks of
/// any size and with notes whose lengths are not known.
#[test]
fn any_settings_end_every_note_and_do_not_depend_on_blocks() {
    let first = Kind::ALL.iter().position(|k| *k == Bend).unwrap();
    let notes: Vec<Plain> = (0..12)
        .map(|i| {
            (
                i * 97,
                i * 97 + 40 + i * 31,
                48 + (i * 5 % 24) as u8,
                40 + i as u8 * 7,
            )
        })
        .collect();
    for (n, kind) in Kind::ALL[first..].iter().enumerate() {
        for round in 0..40u64 {
            let mut d = new(*kind);
            for (i, s) in kind.specs().iter().enumerate() {
                let dice = hash(n as u64 * 100 + round, i as u64);
                let wide = (s.max as i64 - s.min as i64 + 1) as u64;
                // The shortest bounces and the largest numbers come up, too.
                d.values[i] = match dice % 5 {
                    0 => s.min,
                    1 => s.max,
                    _ => (s.min as i64 + below(dice, wide) as i64) as i16,
                };
            }
            if d.kind == ChordFit {
                d.values[0] = 1;
            }
            let longest = notes.iter().map(|n| n.1 - n.0).max().unwrap() * SUB;
            let late = more::wait(&d, unit(120.into())) + d.tail(longest, unit(120.into()));
            let last = notes.iter().map(|n| n.1).max().unwrap() * SUB;
            let out = drive(
                std::slice::from_ref(&d),
                events(&notes, true),
                1500,
                999 * SUB,
            );
            // A second release of a note that was cut short means nothing.
            let mut open: Vec<u64> = vec![];
            let mut end = None;
            for e in &out {
                match e.act {
                    Act::On => open.push(e.id),
                    Act::Off if open.contains(&e.id) => open.retain(|id| *id != e.id),
                    _ => continue,
                }
                end = Some(e.at);
            }
            // Whoever plays it can tell when it is over.
            assert!(
                end.is_none_or(|t| t <= last.max(1500 * SUB) + late + SUB),
                "{d:?}"
            );
            let chain = [d, new(Transpose).with(0, (round % 5) as i16)];
            assert!(Chain(chain.to_vec()).valid());
            play(&chain, &notes, 1500);
        }
    }
}

/// Live keys go through a chain inside the audio callback.
#[test]
fn running_effects_never_touch_the_heap() {
    let first = Kind::ALL.iter().position(|k| *k == Bend).unwrap();
    for kind in &Kind::ALL[first..] {
        let chain = Chain(vec![new(*kind), new(Echo), new(*kind)]);
        let mut engine = Engine::new(&chain, 1, 120);
        engine.listen(Arc::new(Board::default()));
        let mut input = events(
            &(0..200)
                .map(|i| (i * 17, i * 17 + 200, 30 + (i % 70) as u8, 90))
                .collect::<Vec<_>>(),
            false,
        );
        input.sort_unstable();
        let taken = crate::audio::device_tests::allocations(|| {
            let mut from = 0;
            for t in 1..600 {
                let until = t * 16 * SUB;
                let to = input.partition_point(|e| e.at < until);
                engine.run(&input[from..to], until);
                from = to;
            }
            engine.reset();
        });
        assert_eq!(taken, 0, "{kind:?}");
    }
}

#[test]
fn earlier_chains_open_and_save_as_they_were() -> Result<()> {
    // Written by the build before these devices.
    let old = r#"[{"kind":"Arpeggiator","on":true,"values":[2,8,60,1,0,0,4],"steps":[{"velocity":110,"gate":100,"pitch":0},{"velocity":75,"gate":100,"pitch":12}]},{"kind":"Random","on":false,"values":[7,0,0,10,100,0]}]"#;
    let chain = Chain::from_json(old.as_bytes())?;
    assert_eq!(serde_json::to_string(&chain)?, old);
    // What an arpeggiator cannot do is not taken for one.
    let odd = old.replace(r#""pitch":12"#, r#""pitch":12,"chance":50"#);
    assert!(Chain::from_json(odd.as_bytes()).is_err());
    for i in 0..Chain::FACTORY.len() {
        let chain = Chain::factory(i);
        assert!(chain.valid(), "{i}");
        assert_eq!(Chain::from_json(&chain.to_json()?)?, chain);
    }
    Ok(())
}

#[test]
fn the_board_follows_the_song_without_jumping_about() {
    let b = Board::default();
    b.tick(1000);
    b.sync(50_000, 120);
    assert_eq!(b.shift(), 49_000);
    // A little jitter moves it a little, a jump of the song all the way.
    b.sync(50_160, 120);
    assert_eq!(b.shift(), 49_010);
    b.sync(500_000, 120);
    assert_eq!(b.shift(), 499_000);
    // A live key goes to the grid of the song, not to that of the clock.
    let mut engine = Engine::new(&Chain(vec![new(Quantize).with(3, 1)]), 0, 120);
    let board = Arc::new(Board::default());
    board.sync(50 * SUB, 120);
    engine.listen(board);
    let on = Event::on(10 * SUB, 1, 60, 90, 0);
    let out = engine.run(&[on], 200 * SUB);
    assert_eq!(out[0].at, 70 * SUB);
}

/// How a note with its shade is drawn on paper, with all the memory it takes.
fn by_hand(e: &Event) -> (Expression, u32) {
    let s = &e.shade;
    let mut x = e.expression;
    if s.plain() {
        return (x, e.glide);
    }
    if s.pan != 0 {
        let old = match x.points(Lane::Pan) {
            p if p.is_empty() => vec![(0, 0)],
            p => p,
        };
        let moved = |p: Point| (p.0, p.1.saturating_add(s.pan));
        x.draw(Lane::Pan, old.into_iter().map(moved).collect());
    }
    if s.from == 0 {
        if s.cents != 0 {
            let old = match x.points(Lane::Pitch) {
                p if p.is_empty() => vec![(0, 0)],
                p => p,
            };
            let moved = |p: Point| (p.0, p.1.saturating_add(s.cents));
            x.draw(Lane::Pitch, old.into_iter().map(moved).collect());
        }
        return (x, e.glide);
    }
    // Nothing else needs the length of the note, so the curves may last
    // as long as the bend alone.
    let still = |l: Lane| x.points(l).windows(2).all(|w| w[0].1 == w[1].1);
    let own = Lane::ALL.into_iter().all(still);
    let bend = (s.wait as u64 + s.time as u64).clamp(1, u32::MAX as u64) as u32;
    let life = if own { bend } else { e.glide.max(1) };
    let place = |t: f64| {
        (t / life as f64 * LIFE as f64)
            .round()
            .clamp(0., LIFE as f64) as u16
    };
    let mut times: Vec<u16> = x.points(Lane::Pitch).iter().map(|p| p.0).collect();
    times.extend([0, place(s.wait as f64), LIFE]);
    let steps = if s.curve == 0 && own { 1 } else { FINE };
    times.extend(
        (1..=steps).map(|i| place(s.wait as f64 + s.time as f64 * i as f64 / steps as f64)),
    );
    times.sort_unstable();
    times.dedup();
    let old = x;
    let points = times.into_iter().map(|t| {
        let share = t as f64 / LIFE as f64;
        let cents = old.at(Lane::Pitch, share) + s.at(share * life as f64);
        (t, Lane::Pitch.fit(cents))
    });
    let points = points.collect();
    x.draw(Lane::Pitch, points);
    (x, life)
}

/// The song goes on while such curves are drawn.
#[test]
fn bends_are_drawn_without_the_heap_and_as_before() {
    use crate::session::expression;
    let mut n = 7u64;
    let mut pick = move |most: i64| {
        n = hash(n, 11);
        (n % (2 * most as u64 + 1)) as i64 - most
    };
    let mut full = Expression::default();
    let wave = |i: usize| (i as u16 * 128, ((i * 7919) % 2001) as i16 - 1000);
    full.draw(Lane::Pitch, (0..expression::MAX_POINTS).map(wave).collect());
    let mut all = vec![];
    for i in 0..600 {
        let mut e = Event::on(0, i, 60, 90, 1 + pick(40_000).unsigned_abs() as Time);
        match i % 5 {
            0 => {}
            1 => e.expression.slide = pick(1200) as i16,
            2 => e.expression.pan = pick(100) as i8,
            3 => e.expression = full,
            _ => e
                .expression
                .draw(Lane::Pan, vec![(0, -900), (30_000, 990), (LIFE, 1000)]),
        }
        e.glide = pick(90_000).unsigned_abs() as u32;
        e.shade = Shade {
            cents: [0, pick(9_600) as i16][i as usize % 2],
            pan: [0, 0, pick(1_000) as i16][i as usize % 3],
            from: [0, pick(9_600) as i16][i as usize / 2 % 2],
            wait: pick(9_000).unsigned_abs() as u32 * (i as u32 % 2),
            time: pick(90_000).unsigned_abs() as u32,
            curve: [0, pick(100) as i8][i as usize / 3 % 2],
            ..Shade::default()
        };
        all.push(e);
    }
    expression::stock();
    let mut got = Vec::with_capacity(all.len());
    let taken = crate::audio::device_tests::allocations(|| {
        got.extend(all.iter().map(Event::shaded));
    });
    assert_eq!(taken, 0);
    for (e, got) in all.iter().zip(got) {
        assert_eq!(got, by_hand(e), "{:?}", e.shade);
    }
}
