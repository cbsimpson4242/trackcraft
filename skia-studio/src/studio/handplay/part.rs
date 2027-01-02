// SPDX-License-Identifier: GPL-3.0-or-later
//! Which part of the keyboard is whose, for several tracks at once.
use super::*;
use crate::session::control::Input;

impl Studio {
    /// Why no track can be told when it is heard.
    pub(in crate::studio) fn keys_heard_refusal(&self) -> Option<&'static str> {
        let none = self.now.session.tracks.is_empty();
        commands::recording_or_live(self).or(none.then_some(commands::NO_TRACKS))
    }
    /// Hear what is played for the selected tracks always, never, or as they are
    /// armed.
    pub(in crate::studio) fn keys_heard_step(&mut self) -> Result<()> {
        if let Some(why) = self.keys_heard_refusal() {
            bail!(why);
        }
        let (tracks, _) = self.chosen();
        let first = tracks.first().context("Select a track first")?;
        let now = self.now.session.tracks[*first].lane.record.monitor;
        let at = Monitor::ALL.iter().position(|m| *m == now).unwrap_or(0);
        let next = Monitor::ALL[(at + 1) % Monitor::ALL.len()];
        self.arrange_mark("Monitoring of the track", |s| {
            for i in &tracks {
                s.tracks[*i].lane.record.monitor = next;
            }
            Ok(())
        })?;
        let text: &'static str = match next {
            Monitor::Auto => "Heard while armed, or selected with nothing armed",
            Monitor::On => "Always heard while somebody plays",
            Monitor::Off => "Recorded when armed, but not heard",
        };
        self.status = text.into();
        Ok(())
    }
    /// Why the keyboard cannot be split, if it cannot.
    pub(in crate::studio) fn keys_split_refusal(&self) -> Option<&'static str> {
        if let Some(why) = commands::recording_or_live(self) {
            return Some(why);
        }
        let notes = |i: &usize| {
            let t = self.now.session.tracks.get(*i);
            t.is_some_and(|t| t.lane.records(Holds::Notes))
        };
        let (tracks, _) = self.chosen();
        let two = tracks.len() == 2 && tracks.iter().all(notes);
        (!two).then_some("Select two tracks that take notes first")
    }
    /// The first of two selected tracks gets the keys below the one that was
    /// played last, the second one gets that and all above. Both are armed, so
    /// both are heard.
    pub(in crate::studio) fn split_keys(&mut self) -> Result<()> {
        if let Some(why) = self.keys_split_refusal() {
            bail!(why);
        }
        let (mut tracks, _) = self.chosen();
        tracks.sort_unstable();
        // The lowest key leaves nothing for the first one.
        let at = self.handplay.last.unwrap_or(60).max(1);
        let [lowest, highest] = Input::KEYS;
        self.arrange_mark("Split the keyboard", |s| {
            s.tracks[tracks[0]].lane.midi.input.keys = Some([lowest, at - 1]);
            s.tracks[tracks[1]].lane.midi.input.keys = Some([at, highest]);
            Ok(())
        })?;
        for i in &tracks {
            if !self.live.armed(*i) {
                self.arm(*i)?;
            }
        }
        let name = |i: usize| &self.now.session.tracks[i].lane.name;
        self.status = said!(
            "{first} below {key}, {second} from {key} on",
            first = name(tracks[0]),
            second = name(tracks[1]),
            key = piano::name(at)
        );
        Ok(())
    }
    /// Why there are no limits to take away.
    pub(in crate::studio) fn keys_whole_refusal(&self) -> Option<&'static str> {
        if let Some(why) = self.keys_heard_refusal() {
            return Some(why);
        }
        let s = &self.now.session;
        let part = |i: &usize| s.tracks[*i].lane.midi.input.part();
        let limited = self.chosen().0.iter().any(part);
        (!limited).then_some("These tracks take every key already")
    }
    /// The selected tracks take every key and every velocity again.
    pub(in crate::studio) fn whole_keys(&mut self) -> Result<()> {
        if let Some(why) = self.keys_whole_refusal() {
            bail!(why);
        }
        let (tracks, _) = self.chosen();
        self.arrange_mark("Whole keyboard", |s| {
            for i in tracks {
                let input = &mut s.tracks[i].lane.midi.input;
                (input.keys, input.force) = (None, None);
            }
            Ok(())
        })?;
        self.status = say("Every key and every velocity").into();
        Ok(())
    }
}
