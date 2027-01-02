// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of the arrangement one at a time, by track and place, for
//! controllers. The selection of the user stays on its clip.
use super::*;

type At = (usize, usize);

impl Studio {
    /// Clips of a track in the order of time, without the stretch that stands
    /// for a track that has none.
    pub(in crate::studio) fn clips_in_time(&self, track: usize) -> Vec<usize> {
        let Some(t) = self.now.session.tracks.get(track) else {
            return vec![];
        };
        let clips = &t.lane.clips;
        let mut all: Vec<usize> = (0..clips.len()).filter(|&j| !clips[j].is_blank()).collect();
        all.sort_by_key(|&j| (clips[j].start, j));
        all
    }
    /// Change one clip. If it was the selected one, what came of it is
    /// selected now.
    fn clip_change(
        &mut self,
        label: &str,
        at: At,
        edit: impl FnOnce(&mut Session) -> Result<Vec<At>>,
    ) -> Result<()> {
        ensure!(!self.holding(), "Let go of the pointer first");
        let here = (self.now.track, self.now.clip);
        let picked = self.picked();
        let mine = picked.contains(&at);
        let find = |s: &Session, (i, j): At| s.tracks.get(i)?.lane.clips.get(j).cloned();
        let chosen = find(&self.now.session, here);
        let new = self.arrange_change(label, edit)?;
        self.arrange.clips.clear();
        if mine && here == at {
            if let Some(first) = new.first() {
                (self.now.track, self.now.clip) = *first;
                self.pick_clips(new);
            }
            return Ok(());
        }
        // Others may have come before it.
        let clips = self.now.session.tracks.get(here.0).map(|t| &t.lane.clips);
        let same = chosen.and_then(|c| clips?.iter().position(|x| x.start == c.start));
        if let Some(j) = same {
            (self.now.track, self.now.clip) = (here.0, j);
        }
        Ok(())
    }
    /// Select a clip and its track.
    pub(in crate::studio) fn clip_select(&mut self, at: At) -> Result<()> {
        ensure!(!self.holding(), "Let go of the pointer first");
        self.release()?;
        if at.0 != self.now.track {
            self.show_track(at.0)?;
        }
        self.now.clip = at.1;
        self.pick_clips(vec![at]);
        let name = self.now.session.tracks[at.0].lane.clips[at.1].name();
        self.status = said!("Clip {name}", name = known(name));
        Ok(())
    }
    /// Move a clip by so many beats.
    pub(in crate::studio) fn clip_carry(&mut self, at: At, beats: f64) -> Result<()> {
        let s = &self.now.session;
        let map = s.sections();
        let c = &s.tracks[at.0].lane.clips[at.1];
        let from = session::tempo::beat(&map, c.start as f64);
        let to = session::tempo::frame(&map, (from + beats).max(0.));
        let dt = to as i64 - c.start as i64;
        if dt == 0 {
            return Ok(());
        }
        self.clip_change("Move 1 clip", at, |s| {
            s.move_clips_along(&[at], dt, Some, false)
        })
    }
    /// Cut a clip at a beat of the song.
    pub(in crate::studio) fn clip_split(&mut self, at: At, beat: f64) -> Result<()> {
        let map = self.now.session.sections();
        let frame = session::tempo::frame(&map, beat.max(0.));
        self.clip_change("Split clips", at, |s| {
            let (clips, cuts) = s.split_clips_along(&[at], frame)?;
            ensure!(cuts > 0, "The clip is not heard there");
            Ok(clips)
        })
    }
    /// Copy a clip right behind itself.
    pub(in crate::studio) fn clip_repeat(&mut self, at: At) -> Result<()> {
        let span = self.now.session.clip_span(&[at]);
        let (a, b) = span.context("Select a clip first")?;
        self.clip_change("Duplicate 1 clip", at, |s| {
            s.copy_clips_along(&[at], (b - a) as i64, Some, false)
        })
    }
    pub(in crate::studio) fn clip_delete(&mut self, at: At) -> Result<()> {
        self.clip_change("Delete 1 clip", at, |s| {
            s.delete_clips_along(&[at])?;
            let left = s.tracks[at.0].lane.clips.len();
            Ok(vec![(at.0, at.1.min(left.saturating_sub(1)))])
        })
    }
}
