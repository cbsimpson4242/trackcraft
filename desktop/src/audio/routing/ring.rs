// SPDX-License-Identifier: GPL-3.0-or-later
//! Saying which way a signal would feed back into itself.
use crate::session::Session;

const WORDS: &str = "This routing would feed back into itself";
/// Most channels that are named.
const NAMED: usize = 6;

/// A ring among channels, each of which feeds the next one and the last one the
/// first, by position with the tracks first.
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    way: Vec<usize>,
    /// The same with names, once they are known.
    told: Option<String>,
}
impl std::fmt::Display for Ring {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.told.as_deref().unwrap_or(WORDS))
    }
}
impl std::error::Error for Ring {}
impl Ring {
    /// Some ring among those who need each other.
    pub fn find(needs: &[Vec<usize>]) -> Self {
        // Whatever no ring stands in front of is finished in some order.
        let mut done = vec![false; needs.len()];
        let mut after = vec![vec![]; needs.len()];
        let mut missing: Vec<_> = needs.iter().map(Vec::len).collect();
        for (i, needs) in needs.iter().enumerate() {
            needs.iter().for_each(|&n| after[n].push(i));
        }
        let mut ready: Vec<_> = (0..needs.len()).filter(|&i| missing[i] == 0).collect();
        while let Some(i) = ready.pop() {
            done[i] = true;
            for &k in &after[i] {
                missing[k] -= 1;
                if missing[k] == 0 {
                    ready.push(k);
                }
            }
        }
        // Each of the others needs another one of them, so that this comes
        // round.
        let mut way: Vec<usize> = done.iter().position(|d| !d).into_iter().collect();
        while let Some(&i) = way.last() {
            let Some(&next) = needs[i].iter().find(|n| !done[**n]) else {
                break;
            };
            if let Some(from) = way.iter().position(|x| *x == next) {
                way.drain(..from);
                break;
            }
            way.push(next);
        }
        way.reverse();
        // It begins with the first of them, wherever it was entered.
        let first = (0..way.len()).min_by_key(|&i| way[i]).unwrap_or(0);
        way.rotate_left(first);
        Self { way, told: None }
    }
    /// The same with the names of the channels.
    fn names(&self, s: &Session) -> String {
        let name = |i: usize| match i.checked_sub(s.tracks.len()) {
            None => s.tracks[i].lane.name.as_str(),
            Some(b) => s.routing.buses.get(b).map_or("", |b| b.name.as_str()),
        };
        let mut all: Vec<&str> = self.way.iter().map(|&i| name(i)).collect();
        let Some(&first) = all.first() else {
            return WORDS.into();
        };
        if all.len() > NAMED {
            all.truncate(NAMED);
            all.push("…");
        }
        all.push(first);
        format!("{WORDS}: {}", all.join(" → "))
    }
}
/// Which channels, by position with the tracks first, one of them cannot hear
/// without a ring: itself, and whoever has some of it in their own sound.
#[allow(dead_code)] // Classic has no list of sources.
pub fn closing(s: &Session, from: usize) -> Vec<bool> {
    let channels: Vec<_> = s.tracks.iter().map(|t| &t.lane.routing).collect();
    let count = channels.len() + s.routing.buses.len();
    let mut out = vec![false; count];
    // What layers send to a bus is a way that sound goes, too.
    let inner = super::spouts(s);
    let Ok((links, _)) = super::plan(&s.routing, &channels, &super::ears(s), &inner) else {
        return out;
    };
    let mut after = vec![vec![]; count];
    for (i, needs) in super::needs(&links).iter().enumerate() {
        needs.iter().for_each(|&n| after[n].push(i));
    }
    let mut todo = vec![from];
    while let Some(i) = todo.pop() {
        if out.get(i) == Some(&false) {
            out[i] = true;
            todo.extend(&after[i]);
        }
    }
    out
}
/// Whose sound is in that of any of these, and they themselves, by position with
/// the tracks first. None of them can play or send to one of those without a
/// ring.
#[allow(dead_code)] // Classic has no list of buses.
pub fn within(s: &Session, of: &[usize]) -> Vec<bool> {
    let channels: Vec<_> = s.tracks.iter().map(|t| &t.lane.routing).collect();
    let count = channels.len() + s.routing.buses.len();
    let mut out = vec![false; count];
    let inner = super::spouts(s);
    let Ok((links, _)) = super::plan(&s.routing, &channels, &super::ears(s), &inner) else {
        return out;
    };
    let needs = super::needs(&links);
    let mut todo = of.to_vec();
    while let Some(i) = todo.pop() {
        if out.get(i) == Some(&false) {
            out[i] = true;
            todo.extend(&needs[i]);
        }
    }
    out
}
/// Whether an edit made a ring where there was none, and what to say then.
pub fn made(old: &Session, new: &Session) -> Option<String> {
    let e = super::check(new).err()?;
    e.downcast_ref::<Ring>()?;
    super::check(old).is_ok().then(|| e.to_string())
}
/// The error itself, with names.
pub(super) fn named(e: anyhow::Error, s: &Session) -> anyhow::Error {
    match e.downcast::<Ring>() {
        Ok(r) => Ring {
            told: Some(r.names(s)),
            ..r
        }
        .into(),
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_is_found_and_told_from_its_first_channel() {
        // 0 is needed by 1, 2 and 3 need each other by way of 4, and 5 hears
        // all of it.
        let needs = vec![vec![], vec![0], vec![4, 0], vec![2], vec![3, 1], vec![2, 4]];
        assert_eq!(Ring::find(&needs).way, [2, 3, 4]);
        assert_eq!(Ring::find(&[vec![0]]).way, [0]);
        // Two rings: it names one of them.
        let two = vec![vec![1], vec![0], vec![3], vec![2]];
        assert_eq!(Ring::find(&two).way, [0, 1]);
    }
    #[test]
    fn whoever_would_close_a_ring_is_known_beforehand() {
        use super::super::{check, track_key, Key, Output};
        use crate::session::{sequence_track, Sequence, Voice};
        let mut s = Session {
            tracks: vec![],
            ..Session::default()
        };
        for _ in 0..4 {
            let notes = Sequence::new(120, 1);
            let t = sequence_track("T".into(), notes, Voice::Saw, 0, &[]).unwrap();
            s.tracks.push(t);
        }
        let a = s.routing.add("A").unwrap();
        let b = s.routing.add("B").unwrap();
        // The first plays to A, which plays to B, and the third hears A.
        s.tracks[0].lane.routing.output = Output::Bus(a);
        s.routing.buses[0].output = Output::Bus(b);
        s.tracks[2].lane.routing.dynamics.key = Key::Bus(a);
        let keys: Vec<Key> = (0..4).map(|i| track_key(&mut s, i).unwrap()).collect();
        let keys: Vec<Key> = keys.into_iter().chain([a, b].map(Key::Bus)).collect();
        for from in 0..6 {
            let known = closing(&s, from);
            for (to, key) in keys.iter().enumerate().filter(|k| k.0 != from) {
                let mut trial = s.clone();
                match from.checked_sub(4) {
                    None => trial.tracks[from].lane.routing.dynamics.key = *key,
                    Some(b) => trial.routing.buses[b].dynamics.key = *key,
                }
                if from != 2 {
                    assert_eq!(check(&trial).is_err(), known[to], "{from} hears {to}");
                }
            }
            assert!(known[from]);
        }
        assert_eq!(closing(&s, 0), [true, false, true, false, true, true]);
    }
    #[test]
    fn whoever_cannot_be_played_to_is_known_beforehand() {
        use super::super::{check, Key, Output, Send};
        use crate::session::{sequence_track, Sequence, Voice};
        let mut s = Session {
            tracks: vec![],
            ..Session::default()
        };
        for _ in 0..2 {
            let notes = Sequence::new(120, 1);
            let t = sequence_track("T".into(), notes, Voice::Saw, 0, &[]).unwrap();
            s.tracks.push(t);
        }
        let ids: Vec<u16> = (0..5).map(|i| s.routing.add(&format!("{i}")).unwrap()).collect();
        // 0 plays to 1, which sends to 2, and a track listens to 1. The last
        // one hears 3.
        s.routing.buses[0].output = Output::Bus(ids[1]);
        s.routing.buses[1].sends.push(Send {
            bus: ids[2],
            level: 1.,
            pre: false,
        });
        s.tracks[1].lane.routing.dynamics.key = Key::Bus(ids[1]);
        s.routing.buses[4].dynamics.key = Key::Bus(ids[3]);
        check(&s).unwrap();
        for from in 0..7 {
            let known = within(&s, &[from]);
            for (to, id) in ids.iter().enumerate() {
                let mut trial = s.clone();
                match from.checked_sub(2) {
                    None => trial.tracks[from].lane.routing.output = Output::Bus(*id),
                    Some(b) => trial.routing.buses[b].output = Output::Bus(*id),
                }
                assert_eq!(check(&trial).is_err(), known[2 + to], "{from} to {to}");
            }
        }
        // Several at once: nobody that one of them hears.
        let both = within(&s, &[1, 6]);
        assert_eq!(both, [false, true, true, true, false, true, true]);
    }
}
