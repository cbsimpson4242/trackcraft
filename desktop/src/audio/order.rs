// SPDX-License-Identifier: GPL-3.0-or-later
//! Events put in order beside the audio. The sort of the standard library
//! takes room from the heap once a list is long; this one never does.

/// Lists up to this long are put in order one by one.
const FEW: usize = 12;

/// Sort in place. What has the same key stays in the order it came in.
pub(super) fn settle<T, K: Ord>(all: &mut [T], key: &impl Fn(&T) -> K) {
    // Most lists are in order, or nearly so.
    if all.is_sorted_by_key(key) {
        return;
    }
    if all.len() <= FEW {
        for i in 1..all.len() {
            let k = key(&all[i]);
            let at = all[..i].partition_point(|x| key(x) <= k);
            all[at..=i].rotate_right(1);
        }
        return;
    }
    let middle = all.len() / 2;
    settle(&mut all[..middle], key);
    settle(&mut all[middle..], key);
    merge(all, middle, key);
}
/// Join two parts that are in order: half of the longer one is moved past what
/// belongs before it in the other, and the same is done on both sides of it.
fn merge<T, K: Ord>(all: &mut [T], middle: usize, key: &impl Fn(&T) -> K) {
    let (left, right) = (middle, all.len() - middle);
    if left == 0 || right == 0 || key(&all[middle - 1]) <= key(&all[middle]) {
        return;
    }
    if left + right == 2 {
        return all.swap(0, 1);
    }
    let (from, to) = if left >= right {
        let from = left / 2;
        let k = key(&all[from]);
        let to = all[middle..].partition_point(|x| key(x) < k);
        (from, middle + to)
    } else {
        let to = middle + right / 2;
        let k = key(&all[to]);
        (all[..middle].partition_point(|x| key(x) <= k), to)
    };
    all[from..to].rotate_left(middle - from);
    let turned = from + (to - middle);
    merge(&mut all[..turned], from, key);
    merge(&mut all[turned..], middle - from, key);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::device_tests::allocations;

    #[test]
    fn long_lists_are_sorted_as_by_the_library_without_the_heap() {
        let mut seed = 7u64;
        let mut dice = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        for round in 0..400 {
            let len = if round < 200 {
                round
            } else {
                dice(3_000) as usize
            };
            let kinds = [1, 3, 40, 100_000][round % 4];
            // Each one has its number, which tells whether equal ones change
            // places, and is as large as an event.
            let mut all: Vec<(u64, usize, [u64; 6])> =
                (0..len).map(|i| (dice(kinds), i, [i as u64; 6])).collect();
            if round % 3 == 0 {
                // Two lists that are in order, one after the other.
                all[..len / 3].sort_by_key(|x| x.0);
                all[len / 3..].sort_by_key(|x| x.0);
            }
            let mut want = all.clone();
            want.sort_by_key(|x| x.0);
            let took = allocations(|| settle(&mut all, &|x| x.0));
            assert_eq!(took, 0);
            assert!(all == want, "round {round}: {len} of {kinds} kinds");
        }
    }
}
