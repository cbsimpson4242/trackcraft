// SPDX-License-Identifier: GPL-3.0-or-later
//! How folders lie in each other, looked up once for everything that is asked.
//!
//! A track may lie in a folder of its own, so a project can have thousands of
//! both. Whoever asks about more than one of them makes a [`Tree`] first: that
//! takes one walk over the folders and the tracks, and each answer then takes
//! no more than the folders around one thing. It holds numbers alone and knows
//! nothing of what is changed later.
use super::*;
use std::collections::HashMap;

pub struct Tree {
    /// Where each folder stands in the list, by its number.
    at: HashMap<u16, usize>,
    ids: Vec<u16>,
    /// The folder around each one.
    up: Vec<Option<usize>>,
    /// How many folders there are around each one.
    level: Vec<usize>,
    /// The folder that each track lies in.
    own: Vec<Option<usize>>,
    /// First and last of the tracks inside, and how many there are.
    spans: Vec<(usize, usize, usize)>,
    /// Where an empty one stands.
    empty: Vec<usize>,
    /// Whether a folder lies in itself, or in one that does.
    round: bool,
}
impl Tree {
    pub fn new(s: &Session) -> Self {
        Self::among(&s.folders, &s.tracks)
    }
    pub(super) fn among(folders: &[Folder], tracks: &[Track]) -> Self {
        let n = folders.len();
        let mut at = HashMap::with_capacity(n);
        for (k, f) in folders.iter().enumerate() {
            at.entry(f.id).or_insert(k);
        }
        let ids = folders.iter().map(|f| f.id).collect();
        let mut up: Vec<Option<usize>> =
            folders.iter().map(|f| at.get(&f.parent).copied()).collect();
        // From the outside in, so nothing that goes round is ever reached.
        let mut inner: Vec<Vec<usize>> = vec![vec![]; n];
        let mut order = Vec::with_capacity(n);
        for (k, p) in up.iter().enumerate() {
            match p {
                Some(p) => inner[*p].push(k),
                None => order.push(k),
            }
        }
        let mut level = vec![usize::MAX; n];
        order.iter().for_each(|&k| level[k] = 0);
        let mut next = 0;
        while let Some(&k) = order.get(next) {
            next += 1;
            for &i in &inner[k] {
                level[i] = level[k] + 1;
                order.push(i);
            }
        }
        let round = order.len() < n;
        for k in (0..n).filter(|_| round) {
            if level[k] == usize::MAX {
                (level[k], up[k]) = (0, None);
            }
        }
        let own: Vec<_> = tracks.iter().map(|t| at.get(&t.lane.folder).copied()).collect();
        let mut spans = vec![(usize::MAX, 0, 0); n];
        for (i, k) in own.iter().enumerate() {
            if let Some(k) = k {
                let (a, b, count) = spans[*k];
                spans[*k] = (a.min(i), b.max(i), count + 1);
            }
        }
        for &k in order.iter().rev() {
            if let Some(p) = up[k] {
                let (own, all) = (spans[k], &mut spans[p]);
                *all = (all.0.min(own.0), all.1.max(own.1), all.2 + own.2);
            }
        }
        let empty = folders.iter().map(|f| f.at.min(tracks.len())).collect();
        Self {
            at,
            ids,
            up,
            level,
            own,
            spans,
            empty,
            round,
        }
    }
    /// Where a folder stands in the list.
    pub fn index(&self, id: u16) -> Option<usize> {
        self.at.get(&id).copied()
    }
    /// The same for the folder that a track lies in.
    pub fn of(&self, track: usize) -> Option<usize> {
        *self.own.get(track)?
    }
    /// The folder around one, both by their places in the list.
    pub fn around(&self, k: usize) -> Option<usize> {
        self.up[k]
    }
    /// A folder and those around it, by their places, from the inside out.
    pub fn outwards(&self, k: Option<usize>) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(k, |k| self.up[*k])
    }
    /// How many folders lie around one.
    pub fn level(&self, k: usize) -> usize {
        self.level[k]
    }
    /// How many folders a track lies in.
    pub fn depth(&self, track: usize) -> usize {
        self.of(track).map_or(0, |k| self.level[k] + 1)
    }
    /// Whether a track lies in a folder, or in one inside of it.
    pub fn holds(&self, k: usize, track: usize) -> bool {
        self.outwards(self.of(track)).any(|x| x == k)
    }
    /// Whether one folder is another or lies inside of it.
    pub fn within(&self, k: usize, outer: usize) -> bool {
        self.outwards(Some(k)).any(|x| x == outer)
    }
    /// The tracks in a folder and in those inside of it, as
    /// `Session::folder_tracks` has them.
    pub fn tracks(&self, k: usize) -> Range<usize> {
        match self.spans[k] {
            (_, _, 0) => self.empty[k]..self.empty[k],
            (a, b, _) => a..b + 1,
        }
    }
    /// The first track in it, if there is any.
    pub fn first(&self, k: usize) -> Option<usize> {
        let (a, _, count) = self.spans[k];
        (count > 0).then_some(a)
    }
    /// Whether all tracks between its first and last one lie in it.
    pub fn whole(&self, k: usize) -> bool {
        self.tracks(k).len() == self.spans[k].2
    }
    /// Which folders are these or lie inside of them.
    pub fn marked(&self, ids: &[u16]) -> Vec<bool> {
        let chosen: HashSet<u16> = ids.iter().copied().collect();
        let own = |k: usize| chosen.contains(&self.ids[k]);
        (0..self.ids.len()).map(|k| self.outwards(Some(k)).any(own)).collect()
    }
    /// Whether every folder is reached from the outside, no number is there
    /// twice, and none lies deeper than is allowed.
    pub fn sound(&self) -> bool {
        !self.round
            && self.at.len() == self.ids.len()
            && self.level.iter().all(|l| *l < MAX_NESTED)
    }
}
