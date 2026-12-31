// SPDX-License-Identifier: GPL-3.0-or-later
//! What the later settings of the note effects do: notes in, notes out.
use super::{
    again::{echo, repeats, strike},
    shift,
    tests::{drive, events, keys, pairs, play, Plain},
    *,
};
use crate::session::{expression::Lane, key::Key};
use Kind::*;

const ONE: [Plain; 1] = [(0, 960, 60, 100)];
const TRIAD: [Plain; 3] = [(0, 960, 60, 100), (0, 960, 64, 90), (0, 960, 67, 80)];
fn new(kind: Kind) -> Device {
    Device::new(kind)
}
/// At 120 beats a minute a millisecond is 0.96 ticks.
fn ticks(ms: f64) -> i64 {
    (ms * 0.96) as i64
}
/// What notes become while the project is in a key, in blocks of any size and
/// as live keys that are told the key.
fn in_key(chain: &[Device], notes: &[Plain], of: Option<Key>) -> Vec<Plain> {
    let mut input = events(notes, true);
    let end = notes.iter().map(|n| n.1).max().unwrap_or(0);
    input.push(Event::close(end * SUB));
    input.sort_unstable();
    let run = |chunk: Time, live: bool| {
        let chain = Chain(chain.to_vec());
        assert!(chain.valid() && chain.follows());
        let mut engine = Engine::new(&chain, 7, 120);
        if live {
            let board = Arc::new(Board::default());
            board.tune(of);
            engine.listen(board);
        } else {
            engine = engine.keyed(Arc::from([(0, of)]));
        }
        let (mut out, mut now, mut next) = (vec![], 0, 0);
        while next < input.len() || !engine.idle() {
            now += chunk;
            let n = next + input[next..].partition_point(|e| e.at < now);
            out.extend_from_slice(engine.run(&input[next..n], now));
            next = n;
        }
        pairs(&out)
    };
    let all = run(100_000 * SUB, false);
    assert_eq!(run(13 * SUB, false), all);
    assert_eq!(run(480 * SUB, true), all);
    all
}
const C_MAJOR: Option<Key> = Some(Key {
    root: 0,
    scale: 0,
    spelling: key::Spelling::Auto,
});

// -------------------------------------------------------------- arpeggiator

#[test]
fn an_arpeggio_goes_every_way() {
    let line = |more, octaves, spread| {
        let d = new(Arpeggiator)
            .with(arp::MORE, more)
            .with(arp::OCTAVES, octaves)
            .with(arp::SPREAD, spread);
        keys(&play(&[d], &TRIAD, 960))
    };
    for (more, want) in [
        (0, [60, 64, 67, 60, 64, 67, 60, 64]),
        (1, [67, 64, 60, 64, 67, 64, 60, 64]),
        (2, [67, 64, 60, 60, 64, 67, 67, 64]),
        (3, [60, 67, 64, 60, 67, 64, 60, 67]),
        (4, [64, 67, 60, 64, 67, 60, 64, 67]),
        (5, [60, 64, 60, 67, 60, 64, 60, 67]),
        (6, [67, 60, 67, 64, 67, 60, 67, 64]),
        (10, [60, 64, 64, 67, 60, 64, 64, 67]),
        (11, [60, 67, 60, 67, 60, 67, 60, 67]),
        (12, [60, 67, 64, 60, 67, 64, 60, 67]),
    ] {
        assert_eq!(line(more, 1, 0), want, "{}", orders::MORE[more as usize]);
    }
    // Struck high, low, middle, and played the other way round.
    let rolled = [(0, 960, 67, 90), (10, 960, 60, 90), (20, 960, 64, 90)];
    let d = new(Arpeggiator).with(arp::MORE, 7);
    let back = keys(&play(&[d], &rolled, 960));
    assert_eq!(back[1..7], [60, 67, 64, 60, 67, 64]);
    // By chance, and the same every time.
    for more in [8, 9] {
        let d = |seed| new(Arpeggiator).with(arp::MORE, more).with(arp::SEED, seed);
        let long = TRIAD.map(|n| (0, 7680, n.2, n.3));
        let all = keys(&play(&[d(0)], &long, 7680));
        assert_eq!(all, keys(&play(&[d(0)], &long, 7680)));
        assert_ne!(all, keys(&play(&[d(1)], &long, 7680)));
        assert!(all.windows(2).all(|w| w[0] != w[1]), "{all:?}");
    }
    // The four ways of adding octaves.
    assert_eq!(line(0, 2, 0)[..6], [60, 64, 67, 72, 76, 79]);
    assert_eq!(line(0, 2, 1)[..6], [60, 72, 64, 76, 67, 79]);
    let mut mixed = line(0, 2, 2)[..6].to_vec();
    assert_eq!(mixed[1] - mixed[0], 4);
    mixed.sort_unstable();
    assert_eq!(mixed, [60, 64, 67, 72, 76, 79]);
    let two = [(0, 960, 60, 90), (0, 960, 62, 90)];
    let d = new(Arpeggiator).with(arp::OCTAVES, 3).with(arp::SPREAD, 3);
    let wide = keys(&play(std::slice::from_ref(&d), &two, 960));
    assert_eq!(wide, [60, 62, 72, 74, 84, 86, 72, 74]);
    let chords = keys(&play(&[d.with(arp::MODE, 6)], &two, 960));
    assert_eq!(chords[..10], [60, 62, 72, 74, 84, 86, 72, 74, 60, 62]);
}

#[test]
fn an_arpeggio_runs_in_free_time() {
    let d = new(Arpeggiator).with(arp::TIMING, 1).with(arp::TIME, 100);
    let out = play(std::slice::from_ref(&d), &TRIAD, 960);
    let at: Vec<_> = out.iter().map(|n| n.0).collect();
    assert_eq!(at, (0..10).map(|k| k * 96).collect::<Vec<_>>());
    // Eight steps a second, and no grid to wait for.
    let d = d.with(arp::TIMING, 2).with(arp::SPEED, 80);
    let d = d.with(arp::START, 1);
    let late = [(50, 960, 60, 100)];
    let out = play(std::slice::from_ref(&d), &late, 960);
    assert_eq!((out[0].0, out[1].0, out[2].0), (50, 170, 290));
    // At another tempo it takes as long as before.
    let chain = Chain(vec![d]);
    let gap = |bpm: f64| {
        let mut e = Engine::new(&chain, 7, bpm);
        let on = Event::on(0, 1, 60, 90, 0);
        let out = e.run(&[on], 2000 * SUB);
        let ons: Vec<_> = out.iter().filter(|e| e.act == Act::On).collect();
        (ons[1].at - ons[0].at) as f64 / unit(bpm.into())
    };
    for bpm in [60., 97., 240.] {
        assert!((gap(bpm) - 125.).abs() < 0.1, "{bpm}");
    }
}

#[test]
fn an_arpeggio_varies_and_skips() {
    let long = TRIAD.map(|n| (0, 9600, n.2, 100));
    let d = new(Arpeggiator)
        .with(arp::VARY_TIME, 50)
        .with(arp::VARY_LENGTH, 40)
        .with(arp::VARY_VELOCITY, 20);
    let out = play(std::slice::from_ref(&d), &long, 9600);
    assert_eq!(out.len(), 80);
    for (k, n) in out.iter().enumerate() {
        let late = n.0 - k as i64 * 120;
        assert!((0..60).contains(&late), "{late}");
        assert!((80..=120).contains(&n.3));
        assert!((57..=135).contains(&(n.1 - n.0)) || n.1 == 9600, "{n:?}");
    }
    let spread = |f: fn(&Plain) -> i64| {
        let all: Vec<_> = out[..79].iter().map(f).collect();
        all.iter().max().unwrap() - all.iter().min().unwrap()
    };
    assert!(spread(|n| n.0 % 120) > 45 && spread(|n| n.1 - n.0) > 55);
    assert!(spread(|n| n.3.into()) > 30);
    assert_eq!(out, play(std::slice::from_ref(&d), &long, 9600));
    assert_ne!(out, play(&[d.clone().with(arp::SEED, 1)], &long, 9600));
    // Keys that come up take late notes with them.
    let short = [(0, 130, 60, 100)];
    let out = play(&[d.with(arp::VARY_TIME, 100)], &short, 960);
    assert!(out.iter().all(|n| n.1 <= 130));

    // A skipped step is silent and its note comes next, or takes no time.
    let mut d = new(Arpeggiator).with(arp::LENGTH, 4);
    d.pattern()[1].skip = true;
    d.pattern()[2].velocity = 50;
    let out = play(std::slice::from_ref(&d), &TRIAD, 960);
    let at: Vec<_> = out.iter().map(|n| (n.0 / 120, n.2, n.3)).collect();
    let want = [
        (0, 60, 100),
        (2, 64, 45),
        (3, 67, 80),
        (4, 60, 100),
        (6, 64, 45),
        (7, 67, 80),
    ];
    assert_eq!(at, want);
    let out = play(&[d.clone().with(arp::SKIPPED, 1)], &TRIAD, 960);
    let at: Vec<_> = out.iter().map(|n| (n.0 / 120, n.2)).collect();
    let want = [60, 64, 67, 60, 64, 67, 60, 64];
    let want: Vec<_> = want.into_iter().enumerate().collect();
    assert_eq!(
        at,
        want.iter().map(|w| (w.0 as i64, w.1)).collect::<Vec<_>>()
    );
    assert_eq!(out[1].3, 45);
    // It is kept with a project, and nothing is written where there is none.
    let text = String::from_utf8(Chain(vec![d.clone()]).to_json().unwrap()).unwrap();
    assert_eq!(text.matches("skip").count(), 1);
    assert_eq!(Chain::from_json(text.as_bytes()).unwrap().0[0], d);
    d.steps.iter_mut().for_each(|s| s.skip = true);
    assert_eq!(play(&[d], &TRIAD, 960), []);
}

// -------------------------------------------------------- notes of a chord

#[test]
fn added_notes_have_a_chance_and_spread() {
    let d = new(Chord).with(5, 60);
    let spread = d.clone().with(25, 50);
    let step = ticks(50.);
    let out = play(std::slice::from_ref(&spread), &[(0, 200, 60, 100)], 960);
    assert_eq!(
        out,
        [
            (0, 200, 60, 100),
            (step, 200 + step, 64, 100),
            (2 * step, 200 + 2 * step, 67, 100),
            (3 * step, 200 + 3 * step, 72, 60)
        ]
    );
    let down = play(&[spread.clone().with(26, 2)], &ONE, 960);
    assert_eq!(keys(&down), [60, 72, 67, 64]);
    let bare = play(&[spread.clone().with(26, 2).with(16, 0)], &ONE, 960);
    assert_eq!((bare[0].0, keys(&bare)), (0, vec![72, 67, 64]));
    let run: Vec<_> = (0..200).map(|i| (i * 100, i * 100 + 50, 60, 100)).collect();
    // Orders by chance differ from note to note.
    let any = play(&[spread.with(26, 3)], &run, 20_000);
    let first: Vec<_> = any.iter().filter(|n| n.2 != 60).map(|n| n.2).collect();
    assert!([64, 67, 72]
        .iter()
        .all(|k| first.chunks(3).any(|c| c[0] == *k)));
    // Each voice has its own chance.
    let d = d.with(17, 30).with(19, 0);
    let out = play(std::slice::from_ref(&d), &run, 20_000);
    let count = |key| out.iter().filter(|n| n.2 == key).count();
    assert_eq!((count(60), count(67), count(72)), (200, 200, 0));
    assert!((40..80).contains(&count(64)), "{}", count(64));
    assert_eq!(out, play(std::slice::from_ref(&d), &run, 20_000));
    assert_ne!(out, play(&[d.with(27, 3)], &run, 20_000));
}

#[test]
fn a_chord_is_learned() -> Result<()> {
    let mut d = new(Chord).with(28, 2);
    assert_eq!(d.learn(&[67, 60, 63, 74, 60])?, 3);
    assert_eq!(keys(&play(&[d.clone()], &ONE, 960)), [60, 63, 67, 74]);
    assert_eq!(d.get(28), 0);
    assert!(d.valid());
    assert!(d.learn(&[60]).is_err() && d.learn(&[10, 90]).is_err());
    assert!(d.learn(&(60..70).collect::<Vec<_>>()).is_err());
    assert_eq!(keys(&play(&[d], &ONE, 960)), [60, 63, 67, 74]);
    Ok(())
}

// -------------------------------------------------------------------- echo

#[test]
fn echoes_change_their_pace_and_vary() {
    let one = [(0, 100, 60, 100)];
    let at = |d: &Device| -> Vec<i64> {
        play(std::slice::from_ref(d), &one, 200)
            .iter()
            .map(|n| n.0)
            .collect()
    };
    let d = new(Echo).with(echo::REPEATS, 4).with(echo::FEEDBACK, 100);
    assert_eq!(at(&d), [0, 240, 480, 720, 960]);
    let slower = d.clone().with(echo::PACE, 150);
    assert_eq!(at(&slower), [0, 240, 600, 1140, 1950]);
    let faster = d.clone().with(echo::PACE, 50);
    assert_eq!(at(&faster), [0, 240, 360, 420, 450]);
    // They never come closer than ten milliseconds.
    let burst = faster.with(echo::REPEATS, 16);
    let all = at(&burst);
    assert!(all.windows(2).all(|w| w[1] - w[0] >= 9), "{all:?}");
    let loose = d
        .with(echo::VARY_TIME, 40)
        .with(echo::VARY_VELOCITY, 20)
        .with(echo::REPEATS, 16);
    let out = play(std::slice::from_ref(&loose), &one, 200);
    assert_eq!(out.len(), 17);
    for (k, n) in out.iter().enumerate().skip(1) {
        assert!((n.0 - k as i64 * 240).abs() <= 49, "{n:?}");
        assert!((80..=120).contains(&n.3) && (99..=101).contains(&(n.1 - n.0)));
    }
    assert!(out.iter().any(|n| n.0 % 240 > 20) && out.iter().any(|n| n.3 < 90));
    assert_eq!(out, play(std::slice::from_ref(&loose), &one, 200));
    assert_ne!(out, play(&[loose.with(echo::SEED, 9)], &one, 200));
}

#[test]
fn endless_echoes_go_on_until_they_are_stopped() {
    let d = new(Echo)
        .with(echo::REPEATS, 2)
        .with(echo::FEEDBACK, 50)
        .with(echo::PITCH, 2)
        .with(echo::ENDLESS, 2);
    // The last echo stays: neither softer nor higher. All ends with the clip.
    let out = play(std::slice::from_ref(&d), &[(0, 100, 60, 100)], 2400);
    let want: Vec<Plain> = (0..10)
        .map(|k: i64| {
            let n = k.min(2);
            let velocity = [100, 50, 25][n as usize];
            (k * 240, k * 240 + 100, 60 + 2 * n as u8, velocity)
        })
        .collect();
    assert_eq!(out, want);
    // Under a key that is held they do not pile up.
    let held = play(std::slice::from_ref(&d), &[(0, 2000, 60, 100)], 2400);
    assert!(held[3..].iter().all(|n| n.1 - n.0 <= 240), "{held:?}");
    // The next chord takes over, and a key beside one that is down does not.
    let two = [(0, 100, 60, 100), (1250, 1300, 70, 100)];
    let next = d.clone().with(echo::ENDLESS, 1);
    let out = play(std::slice::from_ref(&next), &two, 2400);
    assert!(out.iter().all(|n| (n.0 < 1250) == (n.2 < 66)), "{out:?}");
    let over = [(0, 1000, 60, 100), (500, 600, 70, 100)];
    let out = play(&[next], &over, 2400);
    assert!(out.iter().any(|n| n.0 > 2000 && n.2 == 64));
    // Switched off on the way, they stop at the next one.
    let chain = Chain(vec![d]);
    let moving = Moving(vec![Dial {
        device: 0,
        what: What::Setting(echo::ENDLESS as u16),
    }]);
    let mut e = Engine::moving(&chain, 1, (120.into(), Rate::FILE), &moving, None);
    let turn = |_: usize, t: Time| if t < 1000 * SUB { 1. } else { 0. };
    let input = events(&[(0, 100, 60, 100)], false);
    let out = e.run_with(&input, 9000 * SUB, Some(&turn)).to_vec();
    assert!(e.idle() && pairs(&out).iter().all(|n| n.0 < 1000));
}

// ----------------------------------------------------------------- repeats

#[test]
fn strikes_have_accents_chance_and_free_time() {
    let level = |d: Device| -> Vec<u8> {
        let out = play(&[d], &ONE, 960);
        out.iter().map(|n| n.3).collect()
    };
    let d = new(Repeats)
        .with(repeats::STRONG, 120)
        .with(repeats::WEAK, 50);
    assert_eq!(level(d.clone()), [100; 8]);
    // Three over eight.
    let even = d.clone().with(repeats::ACCENTS, 1);
    assert_eq!(level(even.clone()), [120, 50, 50, 120, 50, 50, 120, 50]);
    let turned = even.with(repeats::SHIFT, 1);
    assert_eq!(level(turned), [50, 50, 120, 50, 50, 120, 50, 120]);
    let listed = d
        .clone()
        .with(repeats::ACCENTS, 2)
        .with(repeats::LENGTH, 3)
        .with(repeats::LIST + 2, 1);
    let want = [120, 50, 120, 120, 50, 120, 120, 50];
    assert_eq!(level(listed.clone()), want);
    for (k, want) in want.iter().enumerate() {
        assert_eq!(strike(&listed, k).map(|s| (s * 100.) as u8), Some(*want));
    }
    // At nothing they are left out.
    assert_eq!(level(listed.with(repeats::WEAK, 0)), [120; 5]);
    let long = [(0, 48_000, 60, 100)];
    let some = d.clone().with(repeats::CHANCE, 40);
    let out = play(std::slice::from_ref(&some), &long, 48_000);
    assert!((130..190).contains(&out.len()), "{}", out.len());
    assert!(out.iter().all(|n| n.0 % 120 == 0));
    assert_eq!(out, play(std::slice::from_ref(&some), &long, 48_000));
    assert_ne!(out, play(&[some.with(repeats::SEED, 2)], &long, 48_000));
    let free = d.with(repeats::TIMING, 1).with(repeats::TIME, 250);
    let out = play(&[free], &ONE, 960);
    let at: Vec<_> = out.iter().map(|n| (n.0, n.1)).collect();
    assert_eq!(at, [(0, 144), (240, 384), (480, 624), (720, 864)]);
}

// ------------------------------------------------------------------- pitch

#[test]
fn transpose_goes_by_cents_and_by_notes_of_the_key() {
    let d = new(Transpose).with(2, -35);
    let out = drive(&[d], events(&ONE, true), 960, 100 * SUB);
    assert_eq!((out[0].key, out[0].shade.cents), (60, -35));
    let (x, _) = out[0].shaded();
    assert_eq!(x.at(Lane::Pitch, 0.5), -35.);
    let run = [(0, 9, 60, 90), (10, 19, 64, 90), (20, 29, 66, 90)];
    let up = new(Transpose).with(3, 2);
    // From between two notes of the key the first step is to the next one.
    assert_eq!(
        keys(&in_key(std::slice::from_ref(&up), &run, C_MAJOR)),
        [64, 67, 69]
    );
    assert_eq!(
        keys(&in_key(std::slice::from_ref(&up), &run, None)),
        [62, 66, 68]
    );
    let down = new(Transpose).with(3, -7);
    assert_eq!(keys(&in_key(&[down], &run, C_MAJOR)), [48, 52, 55]);
    let inside = new(Transpose).with(0, 1).with(4, 1);
    assert_eq!(keys(&in_key(&[inside], &run, C_MAJOR)), [60, 65, 67]);
    assert_eq!(keys(&play(&[up], &run, 60)), [62, 66, 68]);
}

#[test]
fn the_key_filter_moves_by_its_notes_and_keeps_the_others() {
    let run: Vec<Plain> = (60..=65).map(|k| (k as i64, k as i64 + 5, k, 90)).collect();
    // C, D, E and F of C major go a third up.
    let up = new(Scale).with(2, 3).with(4, 2);
    assert_eq!(keys(&play(&[up], &run, 200)), [64, 65, 67, 69]);
    let down = new(Scale).with(2, 1).with(4, -1);
    assert_eq!(keys(&play(&[down], &run, 200)), [59, 60, 60, 62, 62, 64]);
    for other in 0..4 {
        let rest = new(Scale).with(2, other).with(4, 2).with(5, 1);
        assert_eq!(keys(&play(&[rest], &run, 200)), [61, 63]);
    }
    let dorian = Some(Key::new(2, 4));
    let follow = new(Scale).with(FOLLOW, 1).with(4, 1);
    assert_eq!(
        keys(&in_key(&[follow], &run, dorian)),
        [62, 62, 64, 64, 65, 67]
    );
    let none = new(Scale).with(FOLLOW, 1).with(5, 1);
    assert_eq!(in_key(&[none], &run, None), []);
}

#[test]
fn chance_changes_everything_a_note_has() {
    let run: Vec<Plain> = (0..400).map(|i| (i * 10, i * 10 + 5, 60, 64)).collect();
    let still = new(Random).with(4, 0);
    let on = |d: &Device| -> Vec<Event> {
        let mut out = drive(std::slice::from_ref(d), events(&run, true), 4000, 480 * SUB);
        out.retain(|e| e.act == Act::On);
        assert_eq!(out.len(), 400);
        out
    };
    assert!(on(&still)
        .iter()
        .all(|e| (e.key, e.velocity) == (60, 64) && e.shade.plain()));
    // By how much, in the unit of each lane, both ways and in one of them.
    type Read = fn(&Event) -> i32;
    let at: [(usize, i16, Read, i32); 5] = [
        (7, 20, |e| e.velocity as i32 - 64, 20),
        (10, 30, |e| e.shade.timbre.into(), 300),
        (13, 40, |e| e.shade.pressure.into(), 400),
        (16, 50, |e| e.shade.pan.into(), 500),
        (19, 60, |e| e.shade.gain.into(), 600),
    ];
    for (k, amount, read, most) in at {
        let d = still.clone().with(k, amount);
        let all: Vec<_> = on(&d).iter().map(read).collect();
        assert!(all.iter().all(|x| x.abs() <= most));
        assert!(all.iter().any(|x| *x > most * 3 / 4) && all.iter().any(|x| *x < -most * 3 / 4));
        assert_eq!(on(&d), on(&d));
        assert_ne!(on(&d), on(&d.clone().with(5, 4)));
        let up: Vec<_> = on(&d.clone().with(k + 1, 1)).iter().map(read).collect();
        assert!(up.iter().all(|x| *x >= 0));
        let down: Vec<_> = on(&d.clone().with(k + 1, 2)).iter().map(read).collect();
        assert!(down.iter().all(|x| *x <= 0));
        let some = on(&d.with(k + 2, 25));
        let moved = some.iter().filter(|e| read(e) != 0).count();
        assert!((60..140).contains(&moved), "{moved}");
    }
    // They are all there in what an instrument is given, on top of what the
    // note has.
    let mut e = Event::on(0, 1, 60, 90, 960 * SUB);
    e.expression.timbre = 20;
    e.expression.pressure = -50;
    e.shade = Shade {
        timbre: 100,
        pressure: 250,
        gain: -600,
        pan: 70,
        cents: 5,
        ..Shade::default()
    };
    let (x, _) = e.shaded();
    let at = |lane, t| x.at(lane, t);
    assert_eq!(
        (at(Lane::Timbre, 0.5), at(Lane::Pressure, 0.5)),
        (300., 250.)
    );
    assert_eq!((at(Lane::Pan, 0.5), at(Lane::Pitch, 0.5)), (70., 5.));
    assert!((at(Lane::Gain, 0.) - 501.).abs() < 1.);
    assert!((at(Lane::Gain, 1.) - 250.6).abs() < 1.);
    // Pitches as before.
    assert!(shift::RANDOM[7..].iter().all(|s| s.min == 0));
}

// ----------------------------------------------------------- held and ended

#[test]
fn latch_holds_by_strength_and_one_at_a_time() {
    let spans = |d: Device, notes: &[Plain]| -> Vec<(i64, i64)> {
        let mut out = play(&[d], notes, 960);
        out.sort_unstable();
        out.iter().map(|n| (n.0, n.1)).collect()
    };
    // The soft melody over a held note ends with its keys.
    let notes = [
        (0, 50, 48, 100),
        (100, 150, 72, 30),
        (200, 250, 74, 30),
        (600, 610, 50, 100),
    ];
    let d = new(Latch).with(1, 64);
    assert_eq!(
        spans(d, &notes),
        [(0, 600), (100, 150), (200, 250), (600, 960)]
    );
    let chord = [(0, 400, 60, 90), (100, 400, 64, 90), (200, 400, 67, 90)];
    let one = new(Latch).with(2, 1);
    assert_eq!(
        spans(one.clone(), &chord),
        [(0, 100), (100, 200), (200, 960)]
    );
    // A second press of the same key turns it off, another one takes over.
    let taps = [(0, 9, 60, 90), (100, 109, 64, 90), (200, 209, 64, 90)];
    assert_eq!(spans(one.with(0, 1), &taps), [(0, 100), (100, 200)]);
}

#[test]
fn notes_begin_when_keys_come_up() {
    use keep::length::*;
    let notes = [(0, 200, 60, 90), (480, 530, 62, 40)];
    let up = new(Length).with(START, 1);
    let fixed = play(std::slice::from_ref(&up), &notes, 960);
    assert_eq!(fixed, [(200, 320, 60, 90), (530, 650, 62, 40)]);
    let scaled = play(&[up.clone().with(MODE, 1)], &notes, 960);
    assert_eq!(scaled, [(200, 300, 60, 90), (530, 555, 62, 40)]);
    let legato = up.with(MODE, 2);
    let out = play(std::slice::from_ref(&legato), &notes, 960);
    assert_eq!(out, [(200, 530, 60, 90), (530, 960, 62, 40)]);
    // One that begins with the end of the clip still ends.
    let last = play(&[legato], &[(0, 960, 60, 90)], 960);
    assert_eq!((last.len(), last[0].0), (1, 960));
    let even = play(&[new(Length).with(FIXED, 77)], &notes, 960);
    assert_eq!(even, [(0, 120, 60, 77), (480, 600, 62, 77)]);
}

// ------------------------------------------------------------ in the key

#[test]
fn effects_follow_the_key_if_they_are_told_to() {
    let one = [(0, 960, 62, 100)];
    let mut d = new(Arpeggiator).with(arp::OCTAVES, 2).with(arp::LENGTH, 2);
    d.pattern()[1].pitch = 2;
    let plain = keys(&play(std::slice::from_ref(&d), &one, 960));
    assert_eq!(plain[..4], [62, 76, 62, 76]);
    let d = d.with(arp::KEY, 1);
    // A third above D is F, in the octave above.
    assert_eq!(keys(&in_key(&[d], &one, C_MAJOR))[..4], [62, 77, 62, 77]);

    let chord = new(Chord).with(5, 100);
    assert_eq!(
        keys(&play(std::slice::from_ref(&chord), &one, 960)),
        [62, 66, 69, 74]
    );
    let near = chord.clone().with(28, 1);
    assert_eq!(keys(&in_key(&[near], &one, C_MAJOR)), [62, 65, 69, 74]);
    let steps = chord.with(0, 2).with(2, 4).with(4, 7).with(28, 2);
    assert_eq!(
        keys(&in_key(std::slice::from_ref(&steps), &one, C_MAJOR)),
        [62, 65, 69, 74]
    );
    assert_eq!(keys(&in_key(&[steps], &one, None)), [62, 64, 66, 69]);

    let echo = new(Echo)
        .with(echo::PITCH, 2)
        .with(echo::FEEDBACK, 100)
        .with(echo::KEY, 1);
    assert_eq!(keys(&in_key(&[echo], &one, C_MAJOR)), [62, 65, 69, 72]);

    let ball = new(Reflect).with(10, 4).with(13, 1);
    let free = keys(&play(std::slice::from_ref(&ball), &one, 960));
    let tied = keys(&in_key(&[ball.with(14, 1)], &one, C_MAJOR));
    assert_eq!(free.len(), tied.len());
    let of = C_MAJOR.unwrap();
    assert!(tied.iter().all(|k| of.has((*k).into())));
    let down = |k: &u8| *k as i32 - 62;
    for (a, b) in free.iter().zip(&tied) {
        assert_eq!(of.step(62, down(a)), *b as i32);
    }
}

// -------------------------------------------------------------------- tempo

const SHIFT: u64 = RATE as u64;
/// A ramp, a fall, a jump and a change of meter, and one note over all of it.
fn winding(fx: Device, from: u32, len: u32) -> crate::session::Session {
    use crate::session::tempo::{parts, Meter, Point};
    let mut q = Sequence::new(120, 4);
    q.toggle(from, 60, len, 100).unwrap();
    q.fx = Chain(vec![fx]);
    let mut s = crate::session::Session::default();
    let t = crate::session::sequence_track("Keys".into(), q, Voice::Saw, 0, &[]);
    s.tracks.push(t.unwrap());
    let point = |beat: f64, bpm: f64, ramp: bool| Point {
        at: parts(beat),
        bpm: bpm.into(),
        ramp,
    };
    let meter = |beat: f64, over: u8, under: u8| Meter {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[
            point(0., 70., true),
            point(3., 190., true),
            point(5., 95., false),
            point(6., 150., false),
        ],
        &[meter(0., 3, 8), meter(3., 4, 4)],
    )
    .unwrap();
    s
}
/// Frames where the notes of a song begin and end.
fn told(s: &crate::session::Session) -> Vec<(u64, u64)> {
    let t = &s.tracks[0];
    assert!(t.flows());
    let plan = Plan::of(s, t, s.sections().into()).unwrap();
    let parts = Plan::parts(&t.lane.clips, Rate::FILE);
    let part = &parts[0];
    let mut pass = plan.pass_along(part.span(SHIFT), part.flow());
    let (mut out, mut open) = (vec![], Vec::<(u64, u64)>::new());
    let end = part.end + SHIFT;
    // A release of something that has ended already means nothing, as for the
    // voices of a track.
    let mut take = |c: Cue| match (c.on, open.iter().position(|o| o.0 == c.id)) {
        (true, _) => open.push((c.id, c.frame - SHIFT)),
        (false, Some(i)) => out.push((open.swap_remove(i).1, c.frame - SHIFT)),
        (false, None) => {}
    };
    pass.close(end);
    pass.advance(end + plan.tail(), &mut take);
    assert!(open.is_empty());
    out.sort_unstable();
    out
}
fn gaps(all: &[(u64, u64)]) -> Vec<i64> {
    let gap = |w: &[(u64, u64)]| w[1].0 as i64 - w[0].0 as i64;
    all.windows(2).map(gap).collect()
}
#[test]
fn milliseconds_last_as_long_wherever_the_tempo_goes() {
    let near = |gap: i64, want: i64| (gap - want).abs() <= 2;
    let free = |d: Device, want: i64, name: &str| {
        let all = told(&winding(d, 0, 6 * PPQ));
        let gaps = gaps(&all);
        assert!(gaps.len() > 12, "{name}: {gaps:?}");
        assert!(gaps.iter().all(|g| near(*g, want)), "{name}: {gaps:?}");
    };
    let arp = new(Arpeggiator).with(arp::TIMING, 1).with(arp::TIME, 100);
    free(arp.clone(), 4_800, "step time");
    let speed = arp.with(arp::TIMING, 2).with(arp::SPEED, 80);
    free(speed, 6_000, "speed");
    let again = new(Repeats).with(repeats::TIMING, 1);
    free(again.with(repeats::TIME, 90), 4_320, "repeats");
    // The notes of a chord come after each other, in the middle of the ramp and
    // where the tempo jumps.
    let spread = many::SPREAD;
    for from in [2 * PPQ, 5 * PPQ, 6 * PPQ - 40] {
        let all = told(&winding(new(Chord).with(spread, 60), from, PPQ));
        assert_eq!(all.len(), 3);
        assert!(gaps(&all).iter().all(|g| near(*g, 2_880)), "{all:?}");
    }
}
#[test]
fn beats_and_the_closest_echoes_go_along_with_the_tempo() {
    use crate::session::tempo;
    // Echoes on beats are where the song has them.
    let d = new(Echo).with(echo::REPEATS, 6).with(echo::FEEDBACK, 100);
    let s = winding(d.clone(), PPQ, 200);
    let map = s.sections();
    let gap = RATES[d.get(echo::TIME) as usize].0 as f64 / PPQ as f64;
    let all = told(&s);
    assert_eq!(all.len(), 7);
    for (k, n) in all.iter().enumerate() {
        let want = tempo::frame(&map, 1. + k as f64 * gap);
        assert!(n.0.abs_diff(want) <= 1, "{k}: {} {want}", n.0);
    }
    // As they speed up they stay ten milliseconds apart at least.
    let fast = d.with(echo::REPEATS, 12).with(echo::PACE, 25);
    for from in [0, 2 * PPQ, 4 * PPQ] {
        let gaps = gaps(&told(&winding(fast.clone(), from, 100)));
        let last = &gaps[gaps.len() - 6..];
        assert!(last.iter().all(|g| (g - 480).abs() <= 2), "{gaps:?}");
    }
    // A length in beats ends on its beat, over a jump as well.
    let d = new(Length).with(keep::length::MODE, 0);
    let long = RATES[d.get(keep::length::RATE) as usize].0;
    for from in [PPQ, 6 * PPQ - long / 2] {
        let s = winding(d.clone(), from, PPQ);
        let want = tempo::frame(&s.sections(), (from + long) as f64 / PPQ as f64);
        let all = told(&s);
        assert!(all[0].1.abs_diff(want) <= 1, "{all:?} {want}");
    }
}
#[test]
fn live_keys_keep_their_times_as_the_tempo_moves() {
    let step = new(Arpeggiator).with(arp::TIMING, 1).with(arp::TIME, 100);
    let again = new(Repeats).with(repeats::TIMING, 1);
    for d in [step, again.with(repeats::TIME, 100)] {
        let mut e = Engine::live(&Chain(vec![d]), 7, 90.into(), Rate::FILE);
        let (mut now, mut frames, mut ons) = (0, 0., vec![]);
        for i in 0..400u32 {
            // Another tempo with every block of ten milliseconds, up and down.
            let way = (i % 200).min(200 - i % 200);
            let bpm: Bpm = (90. + way as f64 / 2.).into();
            e.pace(bpm);
            let input = [Event::on(0, 1, 60, 90, 0)];
            let input = &input[..usize::from(i == 0)];
            let next = now + (10. * unit(bpm)) as Time;
            for x in e.run(input, next).iter().filter(|x| x.act == Act::On) {
                ons.push(frames + (x.at - now) as f64 / unit(bpm));
            }
            (now, frames) = (next, frames + 10.);
        }
        assert!(ons.len() > 38, "{}", ons.len());
        for w in ons.windows(2) {
            // A step is as long as the tempo at its start says.
            assert!((w[1] - w[0] - 100.).abs() < 6., "{ons:?}");
        }
    }
}
