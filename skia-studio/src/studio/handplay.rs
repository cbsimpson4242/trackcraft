// SPDX-License-Identifier: GPL-3.0-or-later
//! What is played live: which tracks sound under the hands, and what plays
//! them while the song stands.
//!
//! While the song plays, its own playback has a part that runs in the callback
//! of the device (`audio/live.rs`), and the tracks that are played are in it.
//! While the song stands, there is a playback that has nothing but that part.
//! Start and stop put one in the place of the other on the same device, and
//! what is held sounds on.
//!
//! Every key goes over one board (`audio/live/board.rs`), which remembers who
//! got it. A track that nothing plays is heard as the plain tone of the MIDI
//! cue, as is everything while hardware hangs on the project.
use super::*;
use crate::{
    audio::{takes::Roll, Board, Ear},
    session::LiveMidi,
};
use std::time::Duration;

/// A track that was chosen for so long is meant.
const RESTED: Duration = Duration::from_millis(400);

/// The song stands, and only what is played live is heard.
struct Stand {
    play: Playback,
    /// The project as it stands there. None until the playback that was
    /// stopped here has given way to one for that.
    base: Option<Session>,
    /// The state of the project and the place that it was made for.
    of: (u64, u64),
}
#[derive(Default)]
pub(super) struct HandPlay {
    board: Board,
    stand: Option<Stand>,
    /// Something has changed that the state of the project does not tell.
    stale: bool,
    /// What plays it is another thing, though the project is the same.
    other: bool,
    /// Nothing can stand for this state of the project.
    trouble: Option<u64>,
    /// Whether hardware hangs on the project, and on which state of it.
    wired: std::cell::Cell<Option<(u64, bool)>>,
    /// The track that is chosen, and since when.
    chosen: Option<(usize, Instant)>,
}
impl HandPlay {
    /// How many keys are down.
    #[cfg(test)]
    pub(super) fn down(&self) -> usize {
        self.board.down()
    }
    /// What plays now, or answers to keys while nothing does.
    pub(super) fn sounding<'a>(&'a self, play: &'a Option<Playback>) -> Option<&'a Playback> {
        play.as_ref().or(self.stand.as_ref().map(|s| &s.play))
    }
    /// A plug-in came back, or has another latency.
    pub(super) fn again(&mut self) {
        self.other = true;
    }
    pub(super) fn stand_cue(&mut self) -> Option<&mut audio::audition::Cue> {
        self.stand.as_mut().map(|s| &mut s.play.cue)
    }
}
impl Studio {
    /// Somebody plays or listens to single notes, so there has to be something
    /// that answers.
    fn hand_wanted(&self) -> bool {
        let own = self.playing.on || self.playing.panel || self.playing.holding();
        self.midi.monitor || own || self.midi.heard.is_some() && self.play.is_none()
    }
    /// Whether a track has something that plays notes here. What goes to an
    /// instrument outside is sent there at once, and comes back as sound.
    fn hand_can(&self, i: usize) -> bool {
        // Hardware is in step with a mix that runs far ahead.
        let known = self.handplay.wired.get().filter(|w| w.0 == self.now.id);
        let wired = known.map_or_else(|| audio::io::desk::wired(&self.now.session), |w| w.1);
        self.handplay.wired.set(Some((self.now.id, wired)));
        if wired {
            return false;
        }
        self.now.session.tracks.get(i).is_some_and(|t| {
            let l = &t.lane;
            let plays = t.takes_notes() || l.rigged().is_some_and(|r| r.plays());
            plays && !l.mute_keys() && l.midi.output.is_none()
        })
    }
    /// The tracks that are played, and those on which something is still held.
    pub(super) fn hand_tracks(&self) -> Vec<usize> {
        let s = &self.now.session;
        let held = self.handplay.board.held();
        let held = |i: &usize| held.contains(&audio::track_number(s, *i));
        let chosen = |i: usize| i == self.now.track && self.hand_wanted();
        let all = (0..s.tracks.len()).filter(|i| chosen(*i) || held(i));
        all.filter(|i| self.hand_can(*i)).collect()
    }
    fn hand_ears(&self) -> Vec<Ear> {
        let s = &self.now.session;
        let i = self.now.track;
        let pull = self.midi.roll.tools.correct;
        let at = self.play.as_ref().map_or(self.cursor, Playback::position);
        let t = s.tracks.get(i).filter(|_| self.hand_wanted() && self.hand_can(i));
        let ear = t.map(|t| {
            // Drums are no part of a key.
            let drums = t.lane.sequence.as_ref().is_some_and(|q| q.percussive());
            Ear {
                track: audio::track_number(s, i),
                from: t.lane.midi.input.clone(),
                fit: s.tonal.at(at).zip(pull).filter(|_| !drums),
            }
        });
        ear.into_iter().collect()
    }
    /// What plays now, or answers to keys while nothing does.
    pub(super) fn sounding(&self) -> Option<&Playback> {
        self.handplay.sounding(&self.play)
    }
    /// Keys are heard through the track they are for.
    pub(super) fn hand_lives(&self) -> bool {
        self.hand_can(self.now.track) && self.sounding().is_some_and(Playback::lives)
    }
    /// The plain way for notes: a cue beside the mix.
    pub(super) fn cue(&mut self) -> Option<&mut audio::audition::Cue> {
        let stand = self.handplay.stand_cue();
        let play = self.play.as_mut().map(|p| &mut p.cue).or(stand);
        play.or(self.midi.idle_cue.as_mut())
    }
    /// A note or a movement from a port, or from the program itself. False if
    /// no track plays it live.
    pub(super) fn hand_play(&self, port: Option<&str>, m: LiveMidi, at: Instant) -> bool {
        self.handplay.board.play(port, m, at)
    }
    /// Everything that is held comes up.
    pub(super) fn hand_hush(&self) {
        self.handplay.board.silence();
    }
    /// The device is wanted for something else, or another project is.
    pub(super) fn hand_close(&mut self) {
        self.midi.idle_cue = None;
        self.handplay.board.connect(Default::default());
        self.handplay.stand = None;
        self.handplay.trouble = None;
    }
    /// The device of what stands has gone.
    pub(super) fn hand_broken(&self) -> bool {
        // One that was only stopped here waits for the next to take its place.
        let all = self.handplay.stand.as_ref().filter(|s| s.base.is_some());
        all.is_some_and(|s| s.play.done())
    }
    /// The project plays another way now.
    pub(super) fn hand_stale(&mut self) {
        self.handplay.stale = true;
    }
    /// Have the chosen track ready for keys now. False if they are heard
    /// another way.
    pub(super) fn hand_answers(&mut self) -> bool {
        if let Err(e) = self.hand_tick() {
            self.status = own(&format!("{e:#}")).into();
        }
        self.hand_lives()
    }
    /// Keep the tracks that are played in step with what is chosen.
    pub(super) fn hand_tick(&mut self) -> Result<()> {
        #[cfg(test)]
        if self.silent_test() {
            return Ok(());
        }
        let tracks = self.hand_tracks();
        let chosen = self.handplay.chosen.filter(|c| c.0 == self.now.track);
        let chosen = *self
            .handplay
            .chosen
            .insert(chosen.unwrap_or((self.now.track, Instant::now())));
        if let Some(play) = &self.play {
            // What is live stays so until the song stops. Somebody who goes
            // past a track has not chosen it yet, unless a key goes down.
            let passing = play.lives() && chosen.1.elapsed() < RESTED;
            let held = self.handplay.board.held();
            let s = &self.now.session;
            let down = |i: &usize| held.contains(&audio::track_number(s, *i));
            let tracks: Vec<usize> = match passing {
                true => tracks.into_iter().filter(down).collect(),
                false => tracks,
            };
            if !tracks.is_empty() {
                self.hand_join(&tracks)?;
            }
        } else if tracks.is_empty() {
            // Tails are heard until the output of the cue would be closed.
            if self.handplay.stand.is_some() && self.midi.heard.is_none() {
                self.hand_close();
            }
        } else if let Err(e) = self.hand_stand(&tracks) {
            self.handplay.stand = None;
            self.handplay.trouble = Some(self.now.id);
            self.status = said!("Only a plain sound for keys   •   {e:#}", e);
        }
        let line = self.sounding().map(Playback::keys).unwrap_or_default();
        self.handplay.board.connect(line);
        self.handplay.board.listen(self.hand_ears());
        self.direct_tick(&self.handplay.board.clone());
        Ok(())
    }
    /// These tracks are played while the song goes on.
    fn hand_join(&mut self, tracks: &[usize]) -> Result<()> {
        let Some(p) = &self.play else { return Ok(()) };
        let mut live = p.played(&self.now.session);
        if tracks.iter().all(|t| live.contains(t)) || p.done() || p.bound() {
            return Ok(());
        }
        live.extend(tracks);
        live.sort_unstable();
        live.dedup();
        let taping = self.recording().then(|| self.tape_heard()).transpose()?;
        let view = match taping {
            Some(view) => Some(view),
            None => self.lanes_heard()?,
        };
        let looping = match self.recording() {
            true => p.lap().is_some(),
            false => self.looping,
        };
        let s = view.as_ref().unwrap_or(&self.now.session);
        if p.replace_live(s, looping, &live)? {
            self.hold_on();
        }
        Ok(())
    }
    /// The song stands, and these tracks are played.
    fn hand_stand(&mut self, tracks: &[usize]) -> Result<()> {
        let of = (self.now.id, self.cursor);
        if self.handplay.trouble == Some(of.0) {
            return Ok(());
        }
        self.hand_faded();
        let lean = self.phones.lean;
        let same = |x: &Stand| x.base.is_none() || x.play.lean() == lean;
        if !self.handplay.stand.as_ref().is_none_or(same) && self.handplay.board.down() == 0 {
            // Late effects come or go, which nothing may hang on.
            self.handplay.stand = None;
        }
        let other = std::mem::take(&mut self.handplay.other);
        let stale = std::mem::take(&mut self.handplay.stale) || other;
        let fresh = match &self.handplay.stand {
            None => true,
            Some(x) => {
                let same = x.base.is_some() && x.of == of && !stale;
                if same && x.play.played(&self.now.session) == tracks {
                    return Ok(());
                }
                x.base.is_none()
            }
        };
        let still = self.now.session.still(self.cursor);
        let roll = || Roll {
            live: tracks.to_vec(),
            stand: true,
            lean,
            ..Roll::default()
        };
        if !fresh {
            if self.hand_follow(&still, tracks, of, other)? {
                return Ok(());
            }
            self.handplay.stand = None;
        }
        // One that was stopped here sounds on in the next one.
        let before = self.handplay.stand.take().map(|x| x.play);
        if let Some(mut before) = before.filter(|p| p.hands_on(&still)) {
            if let Some(play) = before.change_over(&still, 0, false, None, roll())? {
                self.sync.meet.fading.push(before);
                self.hand_desk();
                self.listening_play(&play);
                self.handplay.stand = Some(Stand {
                    play,
                    base: Some(still),
                    of,
                });
                self.sway_hold();
                return Ok(());
            }
        }
        self.midi.idle_cue = None;
        let roll = roll();
        let play = self.hand_open(&still, roll)?;
        self.listening_play(&play);
        self.handplay.stand = Some(Stand {
            play,
            base: Some(still),
            of,
        });
        self.sway_hold();
        Ok(())
    }
    /// Most tests have no device at all. One that starts the whole program has
    /// the card that its home names.
    #[cfg(test)]
    pub(super) fn silent_test(&self) -> bool {
        self.live.desk.is_none() && std::env::var_os(crate::carry::tests::PROGRAM).is_none()
    }
    fn hand_open(&mut self, s: &Session, roll: Roll) -> Result<Playback> {
        #[cfg(test)]
        if let Some(desk) = &mut self.live.desk {
            let (play, out) = Playback::simulated_roll(s, 0, false, RATE, None, roll)?;
            desk.push(out);
            return Ok(play);
        }
        Playback::on(&self.rig(), s, 0, false, None, roll).context("Check the audio output")
    }
    /// In tests, the device is that of the playback that came last.
    pub(super) fn hand_desk(&mut self) {
        #[cfg(test)]
        if let Some(desk) = &mut self.live.desk {
            let out = desk.last_mut().map(audio::simulated::Output::take);
            desk.extend(out);
        }
    }
    /// Playbacks before the one that stands are taken apart.
    fn hand_faded(&mut self) {
        let Some(x) = &mut self.handplay.stand else {
            return;
        };
        let gone = x.play.faded().min(self.sync.meet.fading.len());
        self.sync.meet.fading.drain(..gone);
    }
    /// What stands plays another state of the project, or other tracks. False
    /// if it cannot.
    fn hand_follow(
        &mut self,
        still: &Session,
        tracks: &[usize],
        of: (u64, u64),
        other: bool,
    ) -> Result<bool> {
        let Some(x) = &mut self.handplay.stand else {
            return Ok(false);
        };
        x.of = of;
        if !other && x.play.played(&self.now.session) == tracks {
            let base = x.base.as_ref().context("Nothing stands")?;
            if device::unchanged(base, still) || self.hand_settings(still) {
                return Ok(true);
            }
        }
        let Some(x) = &mut self.handplay.stand else {
            return Ok(false);
        };
        x.base = Some(still.clone());
        if !x.play.replace_live(still, false, tracks)? {
            return Ok(false);
        }
        self.sway_hold();
        Ok(true)
    }
    /// Where only settings of devices have moved, they move in what stands. It
    /// is done as if that were the song, with the ways that there are for it.
    fn hand_settings(&mut self, still: &Session) -> bool {
        let Some(mut x) = self.handplay.stand.take() else {
            return false;
        };
        let song = std::mem::replace(&mut self.now.session, still.clone());
        let base = std::mem::replace(&mut self.live.base, x.base.take());
        self.play = Some(x.play);
        let done = self.hosted_follow() || self.sound_sync() || self.sway_sync();
        let play = self.play.take();
        x.base = std::mem::replace(&mut self.live.base, base);
        self.now.session = song;
        if let (Some(play), true) = (play, x.base.is_some()) {
            self.handplay.stand = Some(Stand { play, ..x });
        }
        done
    }
    /// What the next playback needs to know about live tracks.
    pub(super) fn hand_roll(&mut self, roll: &mut Roll) {
        roll.lean = self.phones.lean;
        roll.live = self.hand_tracks();
    }
    /// A song begins in place of what stands, if something does. Gives `roll`
    /// back if it has to be played on a device of its own.
    pub(super) fn hand_begin(
        &mut self,
        s: &Session,
        (at, cycle): (u64, bool),
        opening: audio::performance::Opening,
        roll: Roll,
    ) -> Result<std::result::Result<Playback, Roll>> {
        self.midi.idle_cue = None;
        let Some(mut x) = self.handplay.stand.take() else {
            return Ok(Err(roll));
        };
        if roll.live.is_empty() || !x.play.hands_on(s) {
            return Ok(Err(roll));
        }
        let play = x.play.change_over(s, at, cycle, opening, roll)?;
        self.sync.meet.fading.push(x.play);
        self.hand_desk();
        Ok(Ok(play.context("The output is busy")?))
    }
    /// The song was stopped here. True if that playback is kept, since somebody
    /// plays.
    pub(super) fn hand_stops(&self, p: &Playback) -> bool {
        p.lives() && !self.hand_tracks().is_empty()
    }
    pub(super) fn hand_keep(&mut self, play: Playback) {
        self.handplay.stand = Some(Stand {
            play,
            base: None,
            of: (self.now.id, self.cursor),
        });
    }
}
