// SPDX-License-Identifier: GPL-3.0-or-later
//! Working on a clip while it plays from its slot: it is started again from its
//! beginning or from the cursor of the editor that shows it, and what is
//! changed is heard at once or from its next round.
use super::*;
use session::takes::Place;

const NONE: &str = "No clip of the launcher plays on this track";
const CLOSED: &str = "Open the clip that plays in the piano roll or the audio editor first";

impl Studio {
    /// The slot that is heard on the selected track.
    fn again_slot(&self) -> Option<(usize, usize)> {
        self.play.as_ref().filter(|_| self.live.running)?;
        let i = self.now.track;
        Some((i, self.live.sounding(i)?))
    }
    /// The cursor of the open editor as a frame of the clip that plays. Another
    /// clip with the same notes will do.
    fn again_cursor(&self) -> Option<u64> {
        let (i, j) = self.again_slot()?;
        let t = self.now.session.tracks.get(i)?;
        let c = t.lane.slot(j)?;
        if self.tab != Tab::Notes {
            return None;
        }
        if self.events_host() == Some((i, Place::Slot(j))) {
            return Some((self.wave.cursor.max(0.) as u64).min(c.len.saturating_sub(1)));
        }
        let midi::sheet::Look::Clip(open) = self.sheet_look() else {
            return None;
        };
        let t = self.sheet_track()?;
        let phrase = |c: &Region| c.notes.as_ref().map(|n| n.phrase);
        let c = t.lane.slot(j)?;
        let same = phrase(c)? == phrase(t.lane.at_place(open)?)?;
        let at = self.roll_cursor_in(t, c);
        // A cursor outside of what the clip plays starts at its nearer end.
        let last = (c.offset + c.len).saturating_sub(1);
        same.then(|| at.clamp(c.offset, last) - c.offset)
    }
    /// Why the clip cannot start again.
    pub(in crate::studio) fn again_refusal(&self, cursor: bool) -> Option<&'static str> {
        let Some((i, _)) = self.again_slot() else {
            return Some(NONE);
        };
        if self.taking(i) {
            return Some("Finish the recording on this track first");
        }
        (cursor && self.again_cursor().is_none()).then_some(CLOSED)
    }
    /// Whether an editor shows the clip that plays, which can start again.
    pub fn again_shown(&self) -> bool {
        self.again_refusal(true).is_none()
    }
    /// Start the clip that plays once more, at its next launch point or `now`.
    pub(in crate::studio) fn again(&mut self, cursor: bool, now: bool) -> Result<()> {
        if let Some(why) = self.again_refusal(cursor) {
            anyhow::bail!(why);
        }
        let (i, j) = self.again_slot().context(NONE)?;
        let from = match cursor {
            true => Some(self.again_cursor().context(CLOSED)?),
            false => None,
        };
        self.player()?.again(i, from, now)?;
        let name = self.slot_name(i, j);
        let place = if cursor { " from the cursor" } else { "" };
        let when = if now { "" } else { " at its launch point" };
        self.live_status(&format!("{name} starts again{place}{when}"));
        Ok(())
    }
    /// Whether edits of a clip that plays wait for its next round.
    pub(super) fn edits_wait(&self) -> bool {
        self.prefs.set.edits == settings::Edits::Round
    }
    pub(super) fn edits_turn(&mut self, d: i32) {
        self.prefer(|s| s.edits.step(d));
        self.status = match self.edits_wait() {
            true => "Edits of a playing slot are heard from its next round on",
            false => "Edits of a playing slot are heard at once",
        }
        .into();
    }
}
