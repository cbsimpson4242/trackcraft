// SPDX-License-Identifier: GPL-3.0-or-later
//! Notes whose balls meet in one room.
use super::{
    tests::{drive, events, Plain},
    *,
};

/// Straight across a room in 480 ticks, without chance and without losses.
fn straight() -> Device {
    Device::new(Kind::Reflect)
        .with(0, 4)
        .with(1, 0)
        .with(2, 11)
        .with(4, 0)
        .with(8, 0)
        .with(MEETS, 1)
        .with(MEETS + 2, 0)
}
fn heard(d: &Device, notes: &[Plain], end: i64, chunk: Time) -> Vec<Event> {
    drive(std::slice::from_ref(d), events(notes, true), end, chunk)
}
fn strikes(d: &Device, notes: &[Plain], end: i64) -> Vec<(Time, u8)> {
    let mut all = heard(d, notes, end, 100 * SUB);
    all.retain(|e| e.act == Act::On);
    let tick = |t: Time| (t as f64 / SUB as f64).round() as Time;
    let mut all: Vec<_> = all.iter().map(|e| (tick(e.at), e.key)).collect();
    all.sort_unstable();
    all
}

/// By hand: a ball needs 240 ticks from the middle to a wall. The second one is
/// thrown 120 ticks later. The first comes back from the wall at 240, when the
/// other is half way there. A tenth of the room apart, 0.2 of these widths,
/// they touch: after (0.5 - 0.2) / 2 * 240 = 36 ticks. Then the first one has
/// 0.15 to the right wall again, 36 ticks, and the second 1.65 to the left one.
#[test]
fn two_balls_bounce_back_from_each_other() {
    let long: [Plain; 2] = [(0, 4000, 60, 100), (120, 4000, 67, 100)];
    let want = [
        (0, 60),
        (120, 67),
        (240, 60),
        (276, 60),
        (276, 67),
        (312, 60),
        (672, 67),
        (708, 60),
        (708, 67),
        (744, 67),
    ];
    assert_eq!(strikes(&straight(), &long, 4000), want);
    // Off, each flies as if it were alone.
    let off = strikes(&straight().with(MEETS, 0), &long, 4000);
    let alone = [0, 240, 720, 1200, 1680].map(|t| (t, 60));
    let other = [120, 360, 840, 1320, 1800].map(|t| (t, 67));
    let mut both: Vec<_> = alone.into_iter().chain(other).collect();
    both.sort_unstable();
    assert_eq!(off, both);
    // Both strike as far to the side as they are, and as loud as after a wall.
    let d = straight().with(8, 50).with(9, 100);
    let all = heard(&d, &long, 300, 100 * SUB);
    let all: Vec<_> = all.iter().filter(|e| e.act == Act::On).collect();
    let meets: Vec<_> = all
        .iter()
        .filter(|e| (250..300).contains(&(e.at / SUB)))
        .collect();
    let pan: Vec<_> = meets.iter().map(|e| (e.shade.pan, e.velocity)).collect();
    assert_eq!(pan, [(850, 25), (650, 50)]);
}
/// One note by itself does with collisions what it does without.
#[test]
fn a_ball_alone_goes_its_old_way() {
    let one: [Plain; 1] = [(10, 9000, 60, 100)];
    for angle in (0..72).map(|a| a * 5) {
        for (deep, slow, start) in [(100, 0, 0), (40, 30, -60), (375, 10, 80)] {
            let d = straight()
                .with(0, 24)
                .with(4, angle)
                .with(5, deep)
                .with(6, start)
                .with(7, slow)
                .with(8, 5)
                .with(10, 12);
            let on = heard(&d, &one, 9000, 100 * SUB);
            let off = heard(&d.with(MEETS, 0), &one, 9000, 100 * SUB);
            assert_eq!(on.len(), off.len(), "{angle} {deep}");
            for (a, b) in on.iter().zip(&off) {
                assert!((a.at - b.at).abs() <= 2, "{angle} {deep}: {a:?} {b:?}");
                assert_eq!((a.act, a.key, a.velocity), (b.act, b.key, b.velocity));
                assert!((a.shade.pan - b.shade.pan).abs() <= 1);
            }
        }
    }
}
/// Beginning, end, key and velocity.
const CHORD: [Plain; 8] = [
    (0, 700, 48, 100),
    (0, 700, 55, 90),
    (0, 700, 60, 80),
    (30, 330, 64, 110),
    (200, 1100, 67, 70),
    (210, 270, 71, 127),
    (500, 1300, 72, 100),
    (900, 910, 76, 100),
];
/// However time is divided, for each seed again, and never without an end.
#[test]
fn a_full_room_is_the_same_each_time() {
    for ring in [0, 1] {
        for (size, scatter) in [(1, 100), (20, 40), (50, 100)] {
            let d = Device::new(Kind::Reflect)
                .with(0, 64)
                .with(2, 6)
                .with(10, 12)
                .with(13, ring)
                .with(MEETS, 1)
                .with(MEETS + 1, size)
                .with(MEETS + 2, scatter);
            let end = 1500 + (hits::tail(&d, unit(120.into())) / SUB) as i64;
            let all = heard(&d, &CHORD, end, 100 * SUB);
            for chunk in [1, 777, 10_000 * SUB] {
                assert_eq!(
                    all,
                    heard(&d, &CHORD, end, chunk),
                    "{size} {scatter} {chunk}"
                );
            }
            let other = heard(&d.clone().with(MEETS + 3, 1), &CHORD, end, 777);
            assert_ne!(all, other, "{size} {scatter}: the seed does nothing");
            let ons = all.iter().filter(|e| e.act == Act::On).count();
            let offs = all.iter().filter(|e| e.act == Act::Off).count();
            assert_eq!(ons, offs, "a note hangs");
            assert!(ons <= 8 * 65);
            let alone = heard(&d.with(MEETS, 0), &CHORD, end, 777);
            assert!(ons > 8 && all != alone);
        }
    }
}
/// One that only waited for another flies on alone when that one is knocked
/// away. If the wall is too far for it then, it is out, and nobody waits.
#[test]
fn nobody_flies_on_for_ever() {
    let notes: Vec<Plain> = (0..12)
        .map(|i| (i * 97, i * 97 + 40 + i * 31, 48 + i as u8, 100))
        .collect();
    for seed in 0..30 {
        for slow in [60, 90] {
            let d = straight()
                .with(0, 64)
                .with(2, 14)
                .with(5, 111)
                .with(7, slow)
                .with(13, 1)
                .with(MEETS + 1, 50)
                .with(MEETS + 2, 76)
                .with(MEETS + 3, seed);
            // It asks by itself whether all is over in time.
            let all = heard(&d, &notes, 1500, 999 * SUB);
            assert!(all.iter().filter(|e| e.act == Act::On).count() > 12);
        }
    }
}
/// The picture has them inside the walls, and two that meet at one time.
#[test]
fn the_picture_shows_two_balls_that_meet() {
    let mut met = 0;
    for angle in (0..72).map(|a| a * 5) {
        for deep in [25, 100, 400] {
            let d = straight().with(0, 64).with(4, angle).with(5, deep);
            let all = meeting(&d.with(MEETS + 2, 50), 120);
            for list in &all {
                assert!(list.len() <= 65 && list.len() > 1);
                assert!(list.windows(2).all(|w| w[1].at >= w[0].at));
                for h in list {
                    let (x, y) = h.place;
                    assert!(x.abs() <= 1. && y.abs() <= 1. && h.gap.is_finite());
                }
            }
            let at = |t: f64| all[1].iter().any(|h| h.at == t);
            met += all[0].iter().filter(|h| at(h.at)).count();
        }
    }
    assert!(met > 200, "{met}");
}
