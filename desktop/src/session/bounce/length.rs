// SPDX-License-Identifier: GPL-3.0-or-later
//! How long the song is for a modulator that follows how far it is.
//!
//! What is printed never changes that. What a printed clip has behind the old
//! end of the song is its tail: it is heard, and the song goes on for as long,
//! but it does not count, which `Clip::tail` says. Where notes that lie below
//! others are all that reaches so far, what was hidden of them stays there,
//! silenced. Neither is done in a project without such a modulator, which saves
//! as ever.
use super::*;

impl Clip {
    /// Where it ends without the tail of a bounce. None if it is all tail.
    fn body(&self) -> Option<u64> {
        let Some(tail) = self.tail else {
            return Some(self.end());
        };
        let own = tail.saturating_sub(self.offset).min(self.len);
        (own > 0).then_some(self.start + own)
    }
}
impl Session {
    /// Where the song ends for whoever follows how far it is.
    pub fn course(&self) -> u64 {
        if let Some(end) = self.counted {
            return end;
        }
        let clips = self.tracks.iter().flat_map(|t| &t.lane.clips);
        let end = clips.filter_map(Clip::body).max();
        end.unwrap_or_else(|| self.end())
    }
    /// How many clips have a tail that does not count.
    pub fn tails(&self) -> usize {
        let clips = self.tracks.iter().flat_map(|t| &t.lane.clips);
        clips.filter(|c| c.tail.is_some()).count()
    }
    /// A copy to render, whose clips may be cut and silenced: the song is as
    /// long as it was all the same.
    pub(in crate::session) fn copied(&self) -> Self {
        let mut s = self.clone();
        s.counted = Some(self.course());
        s
    }
    /// Keep what is hidden of the clips that this project ends with, silenced,
    /// before something is done to them or to what lies on them.
    pub(in crate::session) fn keep_hidden(&mut self, tracks: impl IntoIterator<Item = usize>) {
        if !modulation::spans(self) {
            return;
        }
        let end = self.course();
        for i in tracks {
            let Some(t) = self.tracks.get_mut(i) else {
                continue;
            };
            let ends = t.clip_ends();
            let clips = &mut t.lane.clips;
            let hidden = |(c, to): &(&Clip, u64)| c.heard() && c.body() == Some(end) && *to < end;
            let all = clips.iter().zip(ends).enumerate();
            let all: Vec<_> = all.filter(|x| hidden(&x.1)).map(|(j, x)| (j, x.1)).collect();
            // One of them is enough for the length.
            let Some((j, to)) = all.into_iter().max_by_key(|x| x.1) else {
                continue;
            };
            match to > clips[j].start {
                true => {
                    let rest = clips[j].slice(to, MAX_FRAMES);
                    clips.extend(rest.map(|c| Clip { silent: true, ..c }));
                    clips[j].len = to - clips[j].start;
                }
                false => clips[j].silent = true,
            }
        }
    }
    /// The song is as long as before for whoever follows it: what goes on
    /// behind `end` in new clips is their tail. True if there is any.
    pub(in crate::session) fn keep_course(&mut self, end: u64) -> Result<bool> {
        if !modulation::spans(self) || self.course() == end {
            return Ok(false);
        }
        let clips = self.tracks.iter_mut().flat_map(|t| &mut t.lane.clips);
        for c in clips.filter(|c| c.body().is_some_and(|x| x > end)) {
            c.tail = Some(c.offset + end.saturating_sub(c.start));
        }
        ensure!(
            self.course() == end,
            "A modulator follows how far the song is, and this would change how long it is. Bounce \
             to a file instead"
        );
        Ok(true)
    }
}
