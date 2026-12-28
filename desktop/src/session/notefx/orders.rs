// SPDX-License-Identifier: GPL-3.0-or-later
//! The ways of the arpeggiator through its notes. All but one follow from the
//! number of the step alone, so a run that is entered anywhere goes on as it
//! would have.
use super::*;

/// After the first ones, which have a setting of their own.
pub(super) const MORE: &[&str] = &[
    "Off",
    "Down-up",
    "Down-up +",
    "Outside in",
    "Inside out",
    "Low between",
    "High between",
    "Played back",
    "Shuffled",
    "Wander",
    "Pairs",
    "Thirds",
    "Odd, even",
];
/// Where the later ways begin among all of them.
const LATER: i16 = 6;
pub(super) const PLAYED: i16 = 4;
pub(super) const RANDOM: i16 = 5;
pub(super) const CHORD: i16 = 6;
const BACK: i16 = LATER + 7;
const SHUFFLED: i16 = LATER + 8;
pub(super) const WANDER: i16 = LATER + 9;
/// How octaves are added.
pub(super) const OCTAVES: &[&str] = &["In turn", "Mixed in", "Shuffled", "Up and back"];

/// One number for both settings of the order.
pub(super) fn way(mode: i16, more: i16) -> i16 {
    if more > 0 {
        LATER + more
    } else {
        mode
    }
}
/// Whether notes go in the order they were struck.
pub(super) fn played(way: i16) -> bool {
    way == PLAYED || way == BACK
}

/// The place that comes `i`th when `n` things are shuffled.
pub(super) fn shuffled(n: u64, seed: u64, i: u64) -> u64 {
    if n < 2 {
        return 0;
    }
    if n <= 64 {
        let mut all: [u8; 64] = std::array::from_fn(|k| k as u8);
        for k in 0..=i {
            let other = k + below(hash(seed, k), n - k);
            all.swap(k as usize, other as usize);
        }
        return all[i as usize].into();
    }
    // Too many for a list. Every step of this can be undone, so no two numbers
    // come out as one, and what falls outside goes round again.
    let bits = 64 - (n - 1).leading_zeros();
    let mask = (1u64 << bits) - 1;
    let mut x = i;
    loop {
        for round in 0..5 {
            let h = hash(seed, round);
            x = x.wrapping_add(h) & mask;
            x = x.wrapping_mul(h >> 20 | 1) & mask;
            x ^= x >> (bits / 2);
        }
        if x < n {
            return x;
        }
    }
}

/// The place among `n` notes for step `count`, from the lowest or the first.
/// `dice` is drawn for this step, and `walk` is where the wanderer is.
pub(super) fn place(
    way: i16,
    n: u64,
    count: u64,
    seed: u64,
    dice: u64,
    walk: &mut Option<u64>,
) -> u64 {
    // Up and back down, with the outer notes once or twice.
    let there = |edge: u64| {
        let lap = (2 * n - 2 + 2 * edge).max(1);
        let i = count % lap;
        if i < n {
            i
        } else {
            lap - 1 + (1 - edge) - i
        }
    };
    let i = count % n;
    // Two steps for each note but one.
    let pair = count % (2 * n - 2).max(1);
    match way {
        1 | BACK => n - 1 - i,
        2 => there(0),
        3 => there(1),
        RANDOM => below(dice, n),
        7 => n - 1 - there(0),
        8 => n - 1 - there(1),
        9 if i.is_multiple_of(2) => i / 2,
        9 => n - 1 - i / 2,
        10 => place(9, n, n - 1 - i, seed, dice, walk),
        11 | 12 if n == 1 => 0,
        11 if pair.is_multiple_of(2) => 0,
        11 => 1 + pair / 2,
        12 if pair.is_multiple_of(2) => n - 1,
        12 => pair / 2,
        SHUFFLED => {
            if n == 2 {
                return (count + hash(seed, n)) % 2;
            }
            let lap = count / n;
            let of = |lap: u64, i: u64| shuffled(n, hash(seed, lap), i);
            // No note twice in a row, from one time through to the next.
            let twice = lap > 0 && n > 2 && of(lap, 0) == of(lap - 1, n - 1);
            match i {
                0 | 1 if twice => of(lap, 1 - i),
                _ => of(lap, i),
            }
        }
        WANDER => {
            let next = match *walk {
                None => below(dice, n),
                Some(_) if n == 1 => 0,
                Some(at) => {
                    let at = at.min(n - 1);
                    match dice >> 63 {
                        _ if at == 0 => 1,
                        _ if at == n - 1 => at - 1,
                        0 => at - 1,
                        _ => at + 1,
                    }
                }
            };
            *walk = Some(next);
            next
        }
        // 1 2, 2 3, 3 4 and so on.
        16 if n > 1 => pair / 2 + pair % 2,
        // 1 3, 2 4, 3 5 and so on.
        17 if n > 2 => {
            let k = count % (2 * n - 4);
            k / 2 + 2 * (k % 2)
        }
        18 => {
            let odd = n.div_ceil(2);
            if i < odd {
                2 * i
            } else {
                2 * (i - odd) + 1
            }
        }
        _ => i,
    }
}

/// How many times a run goes through the keys, for so many octaves.
pub(super) fn turns(how: i16, octaves: u64) -> u64 {
    match how {
        3 => (2 * octaves).saturating_sub(2).max(1),
        _ => octaves,
    }
}
/// The key and the octave at a place of a run.
pub(super) fn split(
    how: i16,
    place: u64,
    keys: u64,
    octaves: u64,
    lap: u64,
    seed: u64,
) -> (u64, u64) {
    let (key, turn) = (place % keys, place / keys);
    match how {
        1 => (place / octaves, place % octaves),
        2 => (key, shuffled(octaves, hash(seed, hash(lap, 0x0C7A)), turn)),
        3 if turn >= octaves => (key, 2 * octaves - 2 - turn),
        _ => (key, turn),
    }
}

/// The step of the pattern for step `count` of a run, and how many steps before
/// it have taken a note. Skipped steps are silent and keep the note for the
/// next one, or take no time. None if every step is skipped.
pub(super) fn step(steps: &[Step], count: u64, gone: bool) -> Option<(usize, u64)> {
    let n = steps.len() as u64;
    if !steps.iter().any(|s| s.skip) {
        return Some(((count % n) as usize, count));
    }
    let on = || steps.iter().enumerate().filter(|(_, s)| !s.skip);
    let each = on().count() as u64;
    if each == 0 {
        return None;
    }
    if gone {
        let at = on().nth((count % each) as usize)?.0;
        return Some((at, count));
    }
    let at = (count % n) as usize;
    let before = steps[..at].iter().filter(|s| !s.skip).count() as u64;
    (!steps[at].skip).then_some((at, count / n * each + before))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first steps through notes counted from 1.
    fn line(way: i16, n: u64, steps: u64) -> Vec<u64> {
        let mut walk = None;
        (0..steps)
            .map(|c| 1 + place(way, n, c, 5, hash(9, c), &mut walk))
            .collect()
    }
    #[test]
    fn every_order_goes_its_way() {
        let want: [(i16, &[u64]); 15] = [
            (0, &[1, 2, 3, 4, 1, 2, 3, 4]),
            (1, &[4, 3, 2, 1, 4, 3, 2, 1]),
            (2, &[1, 2, 3, 4, 3, 2, 1, 2]),
            (3, &[1, 2, 3, 4, 4, 3, 2, 1]),
            (4, &[1, 2, 3, 4, 1, 2, 3, 4]),
            (7, &[4, 3, 2, 1, 2, 3, 4, 3]),
            (8, &[4, 3, 2, 1, 1, 2, 3, 4]),
            (9, &[1, 4, 2, 3, 1, 4, 2, 3]),
            (10, &[3, 2, 4, 1, 3, 2, 4, 1]),
            (11, &[1, 2, 1, 3, 1, 4, 1, 2]),
            (12, &[4, 1, 4, 2, 4, 3, 4, 1]),
            (13, &[4, 3, 2, 1, 4, 3, 2, 1]),
            (16, &[1, 2, 2, 3, 3, 4, 1, 2]),
            (17, &[1, 3, 2, 4, 1, 3, 2, 4]),
            (18, &[1, 3, 2, 4, 1, 3, 2, 4]),
        ];
        for (way, want) in want {
            assert_eq!(line(way, 4, 8), want, "way {way}");
        }
        assert_eq!(line(9, 5, 5), [1, 5, 2, 4, 3]);
        assert_eq!(line(10, 5, 5), [3, 4, 2, 5, 1]);
        assert_eq!(line(17, 5, 6), [1, 3, 2, 4, 3, 5]);
        assert_eq!(line(18, 5, 5), [1, 3, 5, 2, 4]);
        // One note or two never lead outside.
        for way in 0..=LATER + MORE.len() as i16 - 1 {
            assert_eq!(line(way, 1, 9), [1; 9], "way {way}");
            for n in 2..9 {
                assert!(line(way, n, 200).iter().all(|k| (1..=n).contains(k)));
            }
        }
    }
    #[test]
    fn shuffled_plays_each_note_once_and_none_twice_in_a_row() {
        for n in [2, 3, 4, 7, 64, 65, 300] {
            let all = line(SHUFFLED, n, n * 40);
            assert!(all.windows(2).all(|w| w[0] != w[1]), "{n}");
            let mut laps = vec![];
            for lap in all.chunks(n as usize) {
                let mut sorted = lap.to_vec();
                sorted.sort_unstable();
                assert!(sorted.into_iter().eq(1..=n), "{n}");
                laps.push(lap);
            }
            assert!(n == 2 || laps[1..].iter().any(|l| *l != laps[0]), "{n}");
            assert_eq!(all, line(SHUFFLED, n, n * 40));
        }
    }
    #[test]
    fn the_wanderer_goes_to_a_neighbour() {
        let all = line(WANDER, 6, 400);
        assert!(all.windows(2).all(|w| w[0].abs_diff(w[1]) == 1));
        assert!((1..=6).all(|k| all.contains(&k)));
    }
    #[test]
    fn octaves_come_in_four_ways() {
        // Two keys over three octaves.
        let run = |how| -> Vec<(u64, u64)> {
            let all = 2 * turns(how, 3);
            (0..all).map(|i| split(how, i, 2, 3, 0, 8)).collect()
        };
        assert_eq!(run(0), [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)]);
        assert_eq!(run(1), [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]);
        let mixed = run(2);
        let octaves: Vec<_> = mixed.iter().step_by(2).map(|x| x.1).collect();
        assert!((0..3).all(|o| octaves.contains(&o)));
        assert!((0..9).any(|lap| split(2, 0, 2, 3, lap, 8).1 != octaves[0]));
        let back: Vec<_> = run(3).iter().map(|x| x.1).collect();
        assert_eq!(back, [0, 0, 1, 1, 2, 2, 1, 1]);
        assert_eq!([1, 2, 4].map(|o| turns(3, o)), [1, 2, 6]);
    }
    #[test]
    fn skipped_steps_wait_or_take_no_time() {
        let mut steps = [Step::default(); 4];
        let go =
            |steps: &[Step], gone| -> Vec<_> { (0..6).map(|c| step(steps, c, gone)).collect() };
        assert_eq!(go(&steps, false)[5], Some((1, 5)));
        steps[1].skip = true;
        let some = |a, b| Some((a, b));
        let wait = [some(0, 0), None, some(2, 1), some(3, 2), some(0, 3), None];
        assert_eq!(go(&steps, false), wait);
        let gone = [(0, 0), (2, 1), (3, 2), (0, 3), (2, 4), (3, 5)];
        assert_eq!(go(&steps, true), gone.map(Some));
        steps.fill(Step {
            skip: true,
            ..Step::default()
        });
        assert_eq!(go(&steps, true), [None; 6]);
    }
}
