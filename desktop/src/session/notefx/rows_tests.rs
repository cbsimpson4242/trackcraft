// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::tests::{events, play, Plain};
use super::*;
use crate::session::key::Key;

const BAR_T: i64 = BAR as i64;

/// One without any step that is on, with rows of these lengths.
fn blank(lengths: &[i16]) -> Device {
    let mut d = Device::new(Kind::Rows);
    d.rows.clear();
    for (r, n) in lengths.iter().enumerate() {
        d.values[at(r, own::STEPS)] = *n;
    }
    d
}
fn on(d: &mut Device, row: usize, steps: &[usize]) {
    for i in steps {
        d.cell_mut(row, *i).on = true;
    }
}
fn set(d: Device, row: usize, what: usize, value: i16) -> Device {
    d.with(at(row, what), value)
}
/// One key held for a bar.
const KEY: [Plain; 1] = [(0, BAR_T, 60, 100)];
fn starts(all: &[Plain], key: u8) -> Vec<i64> {
    all.iter().filter(|n| n.2 == key).map(|n| n.0).collect()
}

#[test]
fn rows_of_other_lengths_drift_against_each_other() {
    let mut d = blank(&[3, 4, 5]);
    on(&mut d, 0, &[0]);
    on(&mut d, 1, &[0, 3]);
    on(&mut d, 2, &[1]);
    let out = play(&[d], &KEY, BAR_T);
    // Written out by hand, in sixteenths of a bar.
    let by = |all: &[i64]| all.iter().map(|k| k * 120).collect::<Vec<_>>();
    assert_eq!(starts(&out, 36), by(&[0, 3, 6, 9, 12, 15]));
    assert_eq!(starts(&out, 38), by(&[0, 3, 4, 7, 8, 11, 12, 15]));
    assert_eq!(starts(&out, 42), by(&[1, 6, 11]));
    assert_eq!(out.len(), 17);
    assert!(out.iter().all(|n| n.1 - n.0 == 96 && n.3 == 100));
}

#[test]
fn rows_have_rates_directions_and_swing_of_their_own() {
    // Which step plays when, told by velocities.
    let order = |way: i16, n: i16| -> Vec<u8> {
        let mut d = set(blank(&[n]), 0, own::WAY, way);
        for i in 0..n as usize {
            *d.cell_mut(0, i) = Cell {
                on: true,
                velocity: 10 + i as u8,
                ..Cell::default()
            };
        }
        let out = play(&[d], &KEY, BAR_T);
        assert_eq!(out.len(), 16);
        out.iter().map(|n| n.3 - 10).collect()
    };
    assert_eq!(
        order(0, 5),
        [0, 1, 2, 3, 4, 0, 1, 2, 3, 4, 0, 1, 2, 3, 4, 0]
    );
    assert_eq!(
        order(1, 5),
        [4, 3, 2, 1, 0, 4, 3, 2, 1, 0, 4, 3, 2, 1, 0, 4]
    );
    assert_eq!(
        order(2, 4),
        [0, 1, 2, 3, 2, 1, 0, 1, 2, 3, 2, 1, 0, 1, 2, 3]
    );
    assert_eq!(order(2, 1), [0; 16]);
    let dice = order(3, 6);
    assert_eq!(dice, order(3, 6));
    assert!(dice.iter().all(|i| *i < 6) && dice.iter().any(|i| *i != dice[0]));
    let mut d = blank(&[1, 1, 1]);
    for (r, rate) in [(0, 6), (1, 10), (2, 5)] {
        on(&mut d, r, &[0]);
        d = set(d, r, own::RATE, rate);
    }
    let d = set(d, 2, own::SWING, 50);
    let out = play(&[d], &KEY, BAR_T);
    // Triplets, dotted eighths, and sixteenths with every second one late.
    let every = |n: i64| (0..).map(move |k| k * n).take_while(|t| *t < BAR_T);
    assert_eq!(starts(&out, 36), every(160).collect::<Vec<_>>());
    assert_eq!(starts(&out, 38), every(360).collect::<Vec<_>>());
    let swung: Vec<i64> = every(240).flat_map(|t| [t, t + 180]).collect();
    assert_eq!(starts(&out, 42), swung);
    // The step before a late one is longer, and the late one shorter.
    let of: Vec<_> = out.iter().filter(|n| n.2 == 42).collect();
    assert_eq!((of[0].1, of[1].1), (144, 180 + 48));
}

#[test]
fn repeats_share_a_step_and_ties_reach_into_the_next() {
    let mut d = blank(&[8]);
    on(&mut d, 0, &[0, 2, 3, 5, 6]);
    d.cell_mut(0, 0).repeats = 3;
    (d.cell_mut(0, 2).tie, d.cell_mut(0, 3).gate) = (true, 50);
    // One that ends on a step that is off, and one with repeats.
    let c = d.cell_mut(0, 6);
    (c.tie, c.repeats) = (true, 2);
    let half = [(0, 960, 60, 100)];
    let out = play(&[d.clone()], &half, 960);
    let want = [
        (0, 32),
        (40, 72),
        (80, 112),
        (240, 420),
        (600, 696),
        (720, 768),
        (780, 840),
    ];
    let got: Vec<_> = out.iter().map(|n| (n.0, n.1)).collect();
    assert_eq!(got, want);
    // All of it ends with the key, and what is to come does not.
    let out = play(&[d], &[(0, 60, 60, 100)], 960);
    let got: Vec<_> = out.iter().map(|n| (n.0, n.1)).collect();
    assert_eq!(got, [(0, 32), (40, 60)]);
}

#[test]
fn chance_belongs_to_the_seed() {
    let heard = |seed: i16, own_seed: i16, chance: u8| {
        let mut d = blank(&[1]);
        on(&mut d, 0, &[0]);
        d.cell_mut(0, 0).chance = chance;
        let d = set(d, 0, own::SEED, own_seed).with(all::SEED, seed);
        let long = [(0, 8 * BAR_T, 60, 100)];
        starts(&play(&[d], &long, 8 * BAR_T), 36)
    };
    let one = heard(0, 0, 40);
    assert_eq!(one, heard(0, 0, 40));
    assert!((35..68).contains(&one.len()), "{}", one.len());
    assert_ne!(one, heard(1, 0, 40));
    assert_ne!(one, heard(0, 1, 40));
    // Whoever plays at a small chance plays at a larger one as well.
    let more = heard(0, 0, 70);
    assert!(more.len() > one.len() && one.iter().all(|t| more.contains(t)));
    assert_eq!((heard(0, 0, 0).len(), heard(0, 0, 100).len()), (0, 128));
}

#[test]
fn keys_start_rows_hold_them_and_give_them_pitches() {
    let mut d = blank(&[4]);
    on(&mut d, 0, &[0, 1]);
    let start = |how| d.clone().with(all::START, how);
    let keys = [(50, 700, 60, 100), (290, 650, 64, 80)];
    // On the grid of the song, from the first key on, and from every key on.
    let at = |how| starts(&play(&[start(how)], &keys, 960), 36);
    assert_eq!(at(0), [120, 480, 600]);
    assert_eq!(at(1), [50, 170, 530, 650]);
    assert_eq!(at(2), [50, 170, 290, 410]);
    // As loud as the key struck last.
    let loud: Vec<u8> = play(&[start(2)], &keys, 960).iter().map(|n| n.3).collect();
    assert_eq!(loud, [100, 100, 80, 80]);
    // Held after its key, up to the end or another one.
    let held = start(1).with(all::HOLD, 1);
    let out = play(&[held], &[(0, 60, 60, 100), (600, 660, 62, 100)], 960);
    assert_eq!(starts(&out, 36), [0, 120, 480, 600, 720]);
    // Rows that take the keys that are held, moved by a third.
    let takes = |how: i16| {
        let d = set(set(d.clone(), 0, own::PLAYS, how), 0, own::MOVED, 3);
        let two = [(0, 480, 60, 100), (0, 480, 67, 90), (240, 480, 64, 80)];
        let out = play(&[d], &two, 480);
        out.iter().map(|n| (n.0, n.2, n.3)).collect::<Vec<_>>()
    };
    let pair = [(0, 63, 100), (0, 70, 90), (120, 63, 100), (120, 70, 90)];
    assert_eq!(takes(1), pair);
    assert_eq!(takes(2), [(0, 63, 100), (120, 63, 100)]);
    assert_eq!(takes(3), [(0, 70, 90), (120, 70, 90)]);
    assert_eq!(takes(4), [(0, 70, 90), (120, 70, 90)]);
    // A muted row says nothing, and a channel is given to all of its notes.
    let quiet = set(d.clone(), 0, own::MUTE, 1);
    assert!(play(&[quiet], &keys, 960).is_empty());
    let mut engine = Engine::new(&Chain(vec![set(d.clone(), 0, own::CHANNEL, 7)]), 1, 120);
    let out = engine.run(&events(&keys, true)[..1], 200 * SUB).to_vec();
    let on: Vec<_> = out.iter().filter(|e| e.act == Act::On).collect();
    assert!(on.len() == 1 && on[0].channel == 6);
}

// ------------------------------------------------------------------ in a song

fn plan_of(d: Device, notes: &[(u32, u32, u8)], sections: Arc<[Section]>) -> Plan {
    let mut q = Sequence::new(120, 4);
    let note = |&(tick, len, key): &(u32, u32, u8)| Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    q.notes = notes.iter().map(note).collect();
    q.fx = Chain(vec![d]);
    Plan::new(&q, 0, Play::default(), sections)
}
fn span(song: Song, frames: u64) -> Span {
    Span {
        start: 0,
        from: 0,
        to: frames,
        cycle: 0,
        straight: false,
        song,
        pass: 0,
        spot: Default::default(),
        grid: Default::default(),
    }
}
fn cues(mut pass: Pass, step: u64) -> Vec<Cue> {
    let mut out = vec![];
    let mut now = 0;
    while !pass.done() {
        now += step;
        pass.advance(now, |c| out.push(c));
        assert!(now < 10_000_000, "never ends");
    }
    out
}
fn attacks(all: &[Cue]) -> Vec<(u64, u8)> {
    all.iter()
        .filter(|c| c.on)
        .map(|c| (c.frame, c.key))
        .collect()
}
/// Frames of a sixteenth at 120 beats per minute.
const STEP_F: u64 = 6_000;
fn still() -> Arc<[Section]> {
    Arc::new([Section::default()])
}
/// Five steps of which the first is on, that play without any key.
fn free() -> Device {
    let mut d = blank(&[5]).with(all::PLAYS, 1);
    on(&mut d, 0, &[0]);
    d
}

#[test]
fn a_clip_without_notes_plays_rows_from_its_first_frame_to_its_last() {
    let plan = plan_of(free(), &[], still());
    let all = cues(plan.pass(span(Song::default(), 16 * STEP_F)), 512);
    let want: Vec<_> = [0, 5, 10, 15].map(|k| (k * STEP_F, 36)).to_vec();
    assert_eq!(attacks(&all), want);
    assert!(all.iter().all(|c| c.frame <= 16 * STEP_F));
    for step in [1, 77, 6_000, 100_000] {
        assert_eq!(
            cues(plan.pass(span(Song::default(), 16 * STEP_F)), step),
            all
        );
    }
    // One that wants keys has none.
    let plan = plan_of(free().with(all::PLAYS, 0), &[], still());
    assert!(cues(plan.pass(span(Song::default(), 16 * STEP_F)), 512).is_empty());
    // Closed on the way, it stops there.
    let plan = plan_of(free(), &[], still());
    let mut pass = plan.pass(span(Song::default(), 16 * STEP_F));
    let mut out = vec![];
    pass.advance(4 * STEP_F, |c| out.push(c));
    pass.close(5 * STEP_F + 100);
    pass.advance(20 * STEP_F, |c| out.push(c));
    assert!(pass.done());
    assert_eq!(attacks(&out), [(0, 36), (5 * STEP_F, 36)]);
    assert_eq!(out.last().unwrap().frame, 5 * STEP_F + 100);
}

#[test]
fn rows_run_with_the_song_through_clips_loops_and_jumps() {
    // A clip in the fourth sixteenth of the song and a half: the next first
    // step is number five.
    let plan = plan_of(free(), &[], still());
    let at = |song: Song, n: u64| attacks(&cues(plan.pass(span(song, n * STEP_F)), 4_096));
    let from = Song::new(3 * STEP_F as i64 + 3_000, None);
    let want: Vec<_> = [9_000, 39_000, 69_000].map(|f| (f, 36)).to_vec();
    assert_eq!(at(from, 13), want);
    // Every clip goes on where the one before it was: a loop of a bar is not a
    // loop of the row.
    let mut whole = vec![];
    for bar in 0..5u64 {
        let song = Song::new((bar * 16 * STEP_F) as i64, None);
        let own = at(song, 16).into_iter();
        whole.extend(own.map(|c| c.0 + bar * 16 * STEP_F));
    }
    let every: Vec<_> = (0..16).map(|k| k * 5 * STEP_F).collect();
    assert_eq!(whole, every);
    // The song goes round from the middle of step 7 to the middle of step 2,
    // while a launched clip plays on.
    let lap = launcher::Lap {
        from: 2 * STEP_F + 3_000,
        to: 7 * STEP_F + 3_000,
    };
    let round = at(Song::new(0, Some(lap)), 20);
    // Steps 0 and 5, then 5 again five steps after each other.
    let want: Vec<_> = [0, 5, 10, 15].map(|k| (k * STEP_F, 36)).to_vec();
    assert_eq!(round, want);
    let lap = launcher::Lap {
        from: 4 * STEP_F + 1_500,
        to: 7 * STEP_F + 3_000,
    };
    let round = at(Song::new(0, Some(lap)), 14);
    // The round takes 3 steps and a quarter: step 5 comes 3/4 of a step after
    // its beginning.
    let first = 7 * STEP_F + 3_000 + 4_500;
    let want = [0, 5 * STEP_F, first, first + 3 * STEP_F + 1_500];
    assert_eq!(round, want.map(|f| (f, 36)).to_vec());
    // A jump into the middle is the same clip on its way: whoever comes late
    // finds what the others have.
    let whole = cues(plan.pass(span(Song::default(), 64 * STEP_F)), 512);
    let mut late = plan.pass(span(Song::default(), 64 * STEP_F));
    let (mut before, mut after) = (vec![], vec![]);
    late.advance(17 * STEP_F + 777, |c| before.push(c));
    late.advance(80 * STEP_F, |c| after.push(c));
    before.extend(after);
    assert_eq!(before, whole);
}

#[test]
fn rows_keep_to_the_beat_of_a_tempo_that_moves() {
    let point = |at: u64, bpm: u32| tempo::Point {
        at: at * tempo::QUARTER,
        bpm: bpm.into(),
        ramp: false,
    };
    let tempo = tempo::Tempo {
        points: vec![point(0, 120), point(2, 60)],
        ..Default::default()
    };
    let song = Session {
        bpm: 120.into(),
        tempo,
        ..Session::default()
    };
    let sections: Arc<[Section]> = song.sections().into();
    let plan = plan_of(free(), &[], sections.clone());
    let flow = Flow::whole(&sections).unwrap();
    let to = tempo::frame(&sections, 8.);
    let pass = plan.pass_along(span(Song::default(), to), Some(&flow));
    let got = attacks(&cues(pass, 1_000));
    let want: Vec<_> = (0..)
        .map(|k| tempo::frame(&sections, k as f64 * 1.25))
        .take_while(|f| *f < to)
        .map(|f| (f, 36))
        .collect();
    assert!(
        got.len() == want.len() && got.len() == 7,
        "{got:?} {want:?}"
    );
    for (a, b) in got.iter().zip(&want) {
        assert!(a.0.abs_diff(b.0) <= 1, "{got:?} {want:?}");
    }
}

#[test]
fn rows_can_keep_to_the_key_of_the_project() {
    let mut d = blank(&[1]);
    on(&mut d, 0, &[0]);
    let d = set(d, 0, own::KEY, 61).with(all::KEY, 1);
    let mut plan = plan_of(d, &[(0, 1920, 60)], still());
    plan.tonal.set(0, Some(Key::new(0, 0)));
    // C major, then D major from the third beat on.
    plan.tonal.change(48_000, Some(Key::new(2, 0))).unwrap();
    let all = attacks(&cues(plan.pass(span(Song::default(), 96_000)), 512));
    let keys: Vec<u8> = all.iter().map(|c| c.1).collect();
    assert_eq!(keys, [[60; 8], [61; 8]].concat());
}

// -------------------------------------------------------------- what is stored

#[test]
fn every_part_of_a_step_has_an_address_and_is_stored() -> Result<()> {
    let mut d = Device::new(Kind::Rows);
    let mut seen = std::collections::HashSet::new();
    for r in 0..ROWS {
        d.put(at(r, own::STEPS) as u16, LONG as i16);
        for s in 0..LONG {
            for (f, spec) in CELL.iter().enumerate() {
                let p = address(r, s, f);
                assert!(seen.insert(p) && named(p) == Some((r, s, f)));
                let v = spec.min + ((r + s * 3 + f) as i16) % (spec.max - spec.min + 1);
                d.put(p, v);
                assert_eq!(d.at(p), Some(v));
                let name = d.setting_name(p).unwrap();
                assert!(name.starts_with(&format!("Row {} step {} ", r + 1, s + 1)));
            }
        }
    }
    let known: Vec<u16> = d.settings().collect();
    assert_eq!(known.len(), SPECS.len() + seen.len());
    assert!(known.windows(2).all(|w| w[0] < w[1]));
    let chain = Chain(vec![d.clone(), Device::new(Kind::Rows)]);
    assert_eq!(Chain::from_json(&chain.to_json()?)?, chain);
    // Another device has no rows, and says so.
    let mut other = Device::new(Kind::Echo);
    assert!(other.setting(address(0, 0, 0)).is_none());
    other.rows = d.rows.clone();
    assert!(!other.valid());
    other = Device::new(Kind::Rows);
    other.cell_mut(0, 3).repeats = MOST + 1;
    assert!(!other.valid());
    // What was never touched takes no room.
    let mut d = Device::new(Kind::Rows);
    let old = d.rows.clone();
    d.put(address(6, 40, 0), 1);
    d.put(address(6, 40, 0), 0);
    d.trim_rows();
    assert_eq!(d.rows.len(), old.len());
    assert!(!String::from_utf8(Chain(vec![Device::new(Kind::Echo)]).to_json()?)?.contains("rows"));
    Ok(())
}

#[test]
fn rows_can_be_turned_and_shaken() {
    let mut d = blank(&[5, 16]);
    on(&mut d, 0, &[0, 3]);
    d.cell_mut(0, 3).velocity = 40;
    let old = d.clone();
    let steps = |d: &Device| (0..8).filter(|i| d.cell(0, *i).on).collect::<Vec<_>>();
    d.shift_row(0, 1);
    assert_eq!((steps(&d), d.cell(0, 4).velocity), (vec![1, 4], 40));
    d.shift_row(0, 1);
    assert_eq!((steps(&d), d.cell(0, 0).velocity), (vec![0, 2], 40));
    d.shift_row(0, -2);
    assert_eq!(d, old);
    d.shake_row(1, 5);
    let mut same = old.clone();
    same.shake_row(1, 5);
    assert_eq!(d, same);
    assert!(Chain(vec![d.clone()]).valid());
    assert_eq!(d.rows[0], old.rows[0]);
    let mut other = old.clone();
    other.shake_row(1, 6);
    assert_ne!(other, d);
    for seed in 0..200 {
        let mut d = blank(&[3]);
        d.shake_row(0, seed);
        assert!((0..3).any(|i| d.cell(0, i).on) && Chain(vec![d]).valid());
    }
}

/// Settings that move, notes that come at any time and blocks of any size:
/// all that sounds ends, and the size of blocks makes no difference.
#[test]
fn any_rows_end_whatever_they_play_in_blocks_of_any_size() {
    for seed in 0..60u64 {
        let dice = |k: u64, n: u64| below(hash(hash(seed, 77), k), n);
        let mut d = Device::new(Kind::Rows);
        for r in 0..ROWS {
            if dice(r as u64, 2) == 0 {
                d.shake_row(r, hash(seed, r as u64));
            }
        }
        for (i, s) in SPECS.iter().enumerate() {
            if dice(100 + i as u64, 3) == 0 {
                let by = dice(200 + i as u64, (s.max - s.min + 1) as u64);
                d.values[i] = s.min + by as i16;
            }
        }
        let some = |i: u64| {
            let from = dice(400 + i, 1800) as i64;
            let len = 1 + dice(500 + i, 700) as i64;
            (from, from + len, 30 + i as u8 * 3, 90)
        };
        let notes: Vec<Plain> = (0..9).map(some).collect();
        play(&[d.clone()], &notes, 2 * BAR_T);
        // The same with dials.
        let chain = Chain(vec![d]);
        let all: Vec<Dial> = (0..SPECS.len() as u16)
            .chain([address(0, 0, 0), address(1, 1, 3), address(2, 2, 5)])
            .filter(|p| dice(600 + *p as u64, 6) == 0)
            .map(|p| Dial {
                device: 0,
                what: What::Setting(p),
            })
            .collect();
        let moving = Moving(all);
        let turn = |k: usize, t: Time| (hash(seed + k as u64, t as u64 / 9000) % 100) as f32 / 99.;
        let run = |step: Time| {
            let mut engine = Engine::moving(&chain, seed, (120.into(), Rate::FILE), &moving, None);
            engine.open(0);
            let mut input = events(&notes, true);
            input.push(Event::close(BAR_T * 2 * SUB));
            input.sort_unstable();
            let (mut out, mut now, mut next) = (vec![], 0, 0);
            while next < input.len() || !engine.idle() {
                now += step;
                let n = next + input[next..].partition_point(|e| e.at < now);
                out.extend_from_slice(engine.run_with(&input[next..n], now, Some(&turn)));
                next = n;
                assert!(now < 100 * BAR_T * SUB, "never ends");
            }
            out
        };
        let whole = run(10_000_000);
        for step in [777, 48 * SUB] {
            assert_eq!(run(step), whole, "{seed}");
        }
        let mut open = std::collections::HashSet::new();
        for e in &whole {
            match e.act {
                Act::On => assert!(open.insert(e.id), "{seed}"),
                Act::Off => assert!(open.remove(&e.id), "{seed}"),
                _ => {}
            }
        }
        assert!(open.is_empty(), "{seed}");
    }
}
