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
//! The tracks that hear the keys are those that a recording would write them
//! to: the armed ones, or else the selected one. “Heard” of a track adds it
//! always, or never lets it sound. Port, channel, keys and velocities of a track
//! say what it hears, here as in a recording.
//!
//! Every key goes over one board (`audio/live/board.rs`), which remembers who
//! got it. A track that nothing plays is heard as the plain tone of the MIDI
//! cue.
use super::*;
use crate::{
    audio::{takes::Roll, Board, Ear, Struck},
    session::{mixed::Kind as Holds, takes::Monitor, LiveMidi},
};
use std::{collections::VecDeque, time::Duration};

#[path = "handplay/part.rs"]
mod part;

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
    /// The track that is chosen, and since when.
    chosen: Option<(usize, Instant)>,
    /// Keys that are held as others on tracks that play instruments outside.
    bent: std::collections::BTreeMap<usize, Vec<midi::notetools::Bent>>,
    /// The key that went down last, on any keyboard.
    last: Option<u8>,
    /// Where the last keys were heard, by track and moment, in the order in
    /// which they came.
    log: VecDeque<Struck>,
}
/// More than anybody plays in one recording is not needed.
const LOGGED: usize = 1 << 18;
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
    /// Take in where the last keys were heard.
    pub(super) fn heed(&mut self, play: &Option<Playback>) {
        let new = self.sounding(play).map(Playback::struck).unwrap_or_default();
        self.log.extend(new);
        let over = self.log.len().saturating_sub(LOGGED);
        self.log.drain(..over);
    }
    /// The performance frame that was heard when this was played on a track, if
    /// it was heard there in time.
    pub(super) fn frame_of(&self, track: u16, at: Instant) -> Option<f64> {
        // They came nearly in the order of their moments.
        let of = |s: &&Struck| s.track == track && s.at == at;
        self.log.iter().rev().find(of).map(|s| s.frame as f64)
    }
    /// A plug-in came back, or has another latency.
    pub(super) fn again(&mut self) {
        self.other = true;
    }
    pub(super) fn struck(&mut self, m: LiveMidi) {
        if let LiveMidi::On { key, velocity: 1.., .. } = m {
            self.last = Some(key);
        }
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
        self.midi.monitor || own
    }
    /// The tracks that hear what is played on keys, whether or not something
    /// there can play it. Those that are armed for notes are recorded, so they
    /// are heard, and while there are any the selected one has to be one of them.
    pub(super) fn hand_heard(&self) -> Vec<usize> {
        if !self.hand_wanted() {
            return vec![];
        }
        let s = &self.now.session;
        let notes = |i: usize| s.tracks[i].lane.records(Holds::Notes) && self.notes_from(i).is_none();
        let monitor = |i: usize| s.tracks[i].lane.record.monitor;
        let any = (0..s.tracks.len()).any(|i| self.live.armed(i) && notes(i));
        let hears = |i: &usize| {
            let chosen = *i == self.now.track && !any;
            match monitor(*i) {
                // What is not heard, or always, is the sound of an input where
                // the track takes no notes.
                _ if !notes(*i) => chosen,
                Monitor::On => true,
                Monitor::Off => false,
                Monitor::Auto => chosen || self.live.armed(*i),
            }
        };
        (0..s.tracks.len()).filter(hears).collect()
    }
    /// Whether a track has something that plays notes here. What goes to an
    /// instrument outside is sent there at once, and comes back as sound.
    fn hand_can(&self, i: usize) -> bool {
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
        let mut all = self.hand_heard();
        // Something of the project is listened to on the selected track.
        let sample = self.midi.heard.is_some() && self.play.is_none();
        all.extend(Some(self.now.track).filter(|i| sample && *i < s.tracks.len()));
        if !held.is_empty() {
            let held = |i: &usize| held.contains(&audio::track_number(s, *i));
            all.extend((0..s.tracks.len()).filter(held));
        }
        all.retain(|i| self.hand_can(*i));
        // What comes in from the device goes through its track like a clip.
        all.extend(self.listened());
        all.sort_unstable();
        all.dedup();
        all
    }
    fn hand_ears(&self) -> Vec<Ear> {
        let s = &self.now.session;
        let pull = self.midi.roll.tools.correct;
        let at = self.play.as_ref().map_or(self.cursor, Playback::position);
        let key = s.tonal.at(at);
        let all = self.hand_heard().into_iter().filter(|i| self.hand_can(*i));
        all.map(|i| {
            let l = &s.tracks[i].lane;
            // Drums are no part of a key.
            let drums = l.sequence.as_ref().is_some_and(|q| q.percussive());
            Ear {
                track: audio::track_number(s, i),
                from: l.midi.input.clone(),
                fit: key.zip(pull).filter(|_| !drums),
            }
        })
        .collect()
    }
    /// What plays now, or answers to keys while nothing does.
    pub(super) fn sounding(&self) -> Option<&Playback> {
        self.handplay.sounding(&self.play)
    }
    /// Keys are heard through the tracks they are for.
    pub(super) fn hand_lives(&self) -> bool {
        let can = |p: &Playback| {
            p.lives() && self.hand_heard().into_iter().any(|i| self.hand_can(i))
        };
        self.sounding().is_some_and(can)
    }
    /// The selected track answers to notes that are only listened to.
    pub(super) fn hand_samples(&self) -> bool {
        let s = &self.now.session;
        let mine = |p: &Playback| p.lives() && p.played(s).contains(&self.now.track);
        self.hand_can(self.now.track) && self.sounding().is_some_and(mine)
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
    /// A note of the project that is listened to, on the selected track alone.
    pub(super) fn hand_sample(&self, m: LiveMidi) -> bool {
        let track = audio::track_number(&self.now.session, self.now.track);
        self.handplay.board.sample(track, m, Instant::now())
    }
    /// Instruments outside of the computer that the other tracks play get what
    /// is played, too.
    pub(super) fn hand_thru(&mut self, slot: usize, raw: LiveMidi) {
        for i in self.hand_heard() {
            let out = self.now.session.tracks[i].lane.midi.output.is_some();
            if i == self.now.track || !out || !self.hears(i, slot, raw) {
                continue;
            }
            let mut bent = self.handplay.bent.remove(&i).unwrap_or_default();
            let m = self.corrects(i, &mut bent, self.cursor, raw);
            if !bent.is_empty() {
                self.handplay.bent.insert(i, bent);
            }
            self.control.external.thru(i, m);
        }
    }
    /// A key that came over a port, as the thread that reads it has it.
    #[cfg(test)]
    pub(super) fn hand_strike(&mut self, m: LiveMidi, at: Instant) -> bool {
        self.hand_now();
        self.handplay.board.play(None, m, at)
    }
    /// Everything that is held comes up.
    pub(super) fn hand_hush(&mut self) {
        self.handplay.bent.clear();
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
    /// Have the tracks ready for keys now. False if they are heard another way.
    pub(super) fn hand_answers(&mut self) -> bool {
        self.hand_now();
        self.hand_lives()
    }
    /// The same for a note on the selected track that is only listened to.
    pub(super) fn hand_answers_here(&mut self) -> bool {
        self.hand_now();
        self.hand_samples()
    }
    fn hand_now(&mut self) {
        if let Err(e) = self.hand_tick() {
            self.status = format!("{e:#}");
        }
    }
    /// Keep the tracks that are played in step with what is chosen.
    pub(super) fn hand_tick(&mut self) -> Result<()> {
        #[cfg(test)]
        if self.silent_test() {
            return Ok(());
        }
        self.handplay.heed(&self.play);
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
            let down = |i: &usize| {
                let meant = *i != self.now.track || self.live.armed(*i);
                let meant = meant || self.listened().contains(i);
                meant || held.contains(&audio::track_number(s, *i))
            };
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
            self.status = format!("Only a plain sound for keys   •   {e:#}");
        }
        let line = self.sounding().map(Playback::keys).unwrap_or_default();
        self.handplay.board.connect(line);
        let s = &self.now.session;
        let live = self.sounding().map(|p| p.played(s)).unwrap_or_default();
        let live = live.into_iter().map(|i| audio::track_number(s, i)).collect();
        self.handplay.board.listen(self.hand_ears(), live);
        self.direct_tick(&self.handplay.board.clone());
        Ok(())
    }
    /// These tracks are played while the song goes on.
    fn hand_join(&mut self, tracks: &[usize]) -> Result<()> {
        let Some(p) = &self.play else { return Ok(()) };
        let mut live = p.played(&self.now.session);
        if tracks.iter().all(|t| live.contains(t)) || p.done() {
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

#[cfg(test)]
#[path = "handplay/part_tests.rs"]
mod part_tests;
