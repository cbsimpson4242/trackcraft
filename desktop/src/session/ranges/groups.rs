// SPDX-License-Identifier: GPL-3.0-or-later
//! What is in a folder, seen from outside: stretches of time that hold clips
//! of any of its tracks.
use super::super::Session;

/// Stretches that some others cover together, in order. Two that only meet
/// stay apart.
pub fn covered(spans: impl IntoIterator<Item = (u64, u64)>) -> Vec<(u64, u64)> {
    let mut all: Vec<_> = spans.into_iter().filter(|s| s.0 < s.1).collect();
    all.sort_unstable();
    let mut out: Vec<(u64, u64)> = vec![];
    for (a, b) in all {
        match out.last_mut() {
            Some(last) if a < last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

impl Session {
    /// Blocks of clips in a folder and the folders inside it. One begins where
    /// no clip of any track goes on, so that all of its clips lie in it whole.
    pub fn folder_blocks(&self, id: u16) -> Vec<(u64, u64)> {
        let clips = self.tracks[self.folder_tracks(id)]
            .iter()
            .flat_map(|t| t.lane.clips.iter());
        covered(clips.filter(|c| !c.is_blank()).map(|c| (c.start, c.end())))
    }
    /// The clips of a folder that touch a stretch of time.
    pub fn folder_clips(&self, id: u16, (a, b): (u64, u64)) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for i in self.folder_tracks(id) {
            for (j, c) in self.tracks[i].lane.clips.iter().enumerate() {
                if !c.is_blank() && c.start < b && c.end() > a {
                    out.push((i, j));
                }
            }
        }
        out
    }
    /// Whether all of some clips are among the picked ones, or lie unheard
    /// below one of those. The picked ones are in order.
    pub fn stand_for(&self, picked: &[(usize, usize)], all: &[(usize, usize)]) -> bool {
        let span = |c: &(usize, usize)| {
            let clip = &self.tracks[c.0].lane.clips[c.1];
            (clip.start, clip.end())
        };
        let below = |c: &(usize, usize)| {
            let (a, b) = span(c);
            let above = picked.iter().filter(|p| p.0 == c.0 && p.1 > c.1);
            above.map(span).any(|p| p.0 <= a && b <= p.1)
        };
        let on = |c: &(usize, usize)| picked.binary_search(c).is_ok() || below(c);
        !picked.is_empty() && !all.is_empty() && all.iter().all(on)
    }
}
