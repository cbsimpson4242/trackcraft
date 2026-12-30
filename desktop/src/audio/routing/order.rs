// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding channels by their identifiers, and the order in which they are
//! worked out, without comparing each one with every other.
use std::{cmp::Reverse, collections::BinaryHeap};

/// Where identifiers are in a list, for many questions about the same one.
#[derive(Default)]
pub struct Ids(Vec<(u16, u32)>);
impl Ids {
    /// Of several with the same identifier the first one counts. Zero is none.
    pub fn new(ids: impl Iterator<Item = u16>) -> Self {
        let mut all: Vec<_> = (0..).zip(ids).map(|(i, id)| (id, i)).collect();
        all.sort_unstable();
        all.dedup_by_key(|x| x.0);
        Self(all)
    }
    pub fn at(&self, id: u16) -> Option<usize> {
        let found = self.0.binary_search_by_key(&id, |x| x.0).ok()?;
        (id != 0).then(|| self.0[found].1 as usize)
    }
}

/// An order in which each comes after all that it needs. Of those that could be
/// next, it is always the first in the list. None if some need each other.
pub fn sorted(needs: &[Vec<usize>]) -> Option<Vec<usize>> {
    let mut after = vec![vec![]; needs.len()];
    let mut missing: Vec<_> = needs.iter().map(Vec::len).collect();
    for (i, needs) in needs.iter().enumerate() {
        needs.iter().for_each(|&n| after[n].push(i));
    }
    let ready = (0..needs.len()).filter(|&i| missing[i] == 0);
    let mut ready: BinaryHeap<_> = ready.map(Reverse).collect();
    let mut order = Vec::with_capacity(needs.len());
    while let Some(Reverse(next)) = ready.pop() {
        order.push(next);
        for &i in &after[next] {
            missing[i] -= 1;
            if missing[i] == 0 {
                ready.push(Reverse(i));
            }
        }
    }
    (order.len() == needs.len()).then_some(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the order was found before there could be thousands of channels. The
    /// sum of floats depends on it, so it has to stay the same.
    fn slowly(needs: &[Vec<usize>]) -> Option<Vec<usize>> {
        let mut done = vec![false; needs.len()];
        let mut order = vec![];
        while order.len() < needs.len() {
            let free = |i: &usize| !done[*i] && needs[*i].iter().all(|&n| done[n]);
            let next = (0..needs.len()).find(free)?;
            done[next] = true;
            order.push(next);
        }
        Some(order)
    }
    #[test]
    fn the_order_is_the_one_it_has_always_been() {
        let mut x = 5u64;
        let mut roll = |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 20) as usize % n.max(1)
        };
        let mut loops = 0;
        for round in 0..400 {
            let count = 1 + roll(60);
            let needs: Vec<Vec<usize>> = (0..count)
                .map(|i| {
                    // Most rounds have no loops, and every order of places.
                    let any = round % 5 == 0;
                    let pick = |n: usize| if round % 2 == 0 { n } else { count - 1 - n };
                    let own = if round % 2 == 0 { i } else { count - 1 - i };
                    let most = if any { count } else { own };
                    let many = roll(4).min(most);
                    (0..many).map(|_| pick(roll(most))).collect()
                })
                .collect();
            let order = sorted(&needs);
            loops += order.is_none() as usize;
            assert_eq!(order, slowly(&needs));
        }
        assert!((10..200).contains(&loops), "{loops}");
    }
    #[test]
    fn identifiers_are_found_where_the_first_of_them_is() {
        let ids = Ids::new([7, 0, 3, 7, 65_535, 0].into_iter());
        let at = [7, 3, 65_535, 0, 4].map(|id| ids.at(id));
        assert_eq!(at, [Some(0), Some(2), Some(4), None, None]);
        assert_eq!(Ids::default().at(1), None);
    }
}
