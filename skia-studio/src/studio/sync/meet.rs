// SPDX-License-Identifier: GPL-3.0-or-later
//! The transport and the tempo map in a shared session.
//!
//! **Tempo.** A song in one tempo has the tempo of the session: a change here
//! is a change for everyone, and one of theirs is one here. Who joins takes
//! over what is there.
//!
//! **Tempo maps.** A song with a tempo map cannot take over a tempo, so either
//! the session follows its map or it plays by itself:
//!
//! * The session follows the map of at most one member, the one that leads.
//!   While somebody leads, nobody else sets the tempo.
//! * With *Automatic*, a song with a map begins to lead when it starts to play
//!   and nobody leads yet, and stops leading when it stops.
//! * With *This song leads*, it does so also if somebody else led before. With
//!   *Others lead*, never.
//! * A song with a map that does not lead plays its own map. Where that has
//!   the tempo of the session, within what can be made up for without being
//!   heard, it is kept on the beat. Elsewhere it is apart, which is shown.
//!
//! **Beats.** A copy that is alone gives the session its own beat. With others
//! there it begins on a bar line of the session, or on every second, fourth or
//! eighth one, as launches are set to. From the middle of a bar it begins as
//! far from a line as its playhead is from one of its own. With launches at
//! once it goes on from the part of the bar the others are at. Copies that
//! start together do so with the beat that the first one says, and who hears
//! of it too late comes in where it would have been by then. It stays with
//! the others: by playing a little faster or slower, or, further away than
//! `JUMP`, by going on at the right place from the next bar line.
use super::{
    member::View,
    net::{Link, Place, Reach},
    rail::Rail,
    wire::{Flags, Stamp, Timeline, BEAT},
    *,
};
use crate::studio::control::external::Turn;
use crate::{audio::Begin, session::launcher::Quantum};
use serde::{Deserialize, Serialize};

/// Seconds in which a distance is made up for, at a speed of at most `STEER`.
const CATCH: f64 = 2.;
/// What is closer than this is left alone.
const CLOSE: f64 = 0.0003;
/// What is further away than this jumps.
pub(crate) const JUMP: f64 = 0.03;
/// Seconds that a jump waits for a bar line, or else takes any beat.
const PATIENCE: f64 = 4.;
/// Seconds between two looks at the clocks.
const LOOK: f64 = 0.05;
/// Seconds that others need to get ready when all start together.
const READY: f64 = 0.25;
const SOON: f64 = 0.1;

/// Whose tempo map counts, where there is a choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Leading {
    #[default]
    Automatic,
    Here,
    Others,
}
impl Leading {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Here, Self::Others];
    pub fn name(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Here => "This song leads",
            Self::Others => "Others lead",
        }
    }
}

/// What this copy does in a session, beyond what every member does.
#[derive(Default)]
pub(crate) struct Meet {
    pub link: Option<Link>,
    /// As of the last refresh.
    pub view: View,
    /// The tempo that the song and the session last had in common.
    agreed: Option<Bpm>,
    /// Another tempo of the session, since when, and when one was last taken.
    coming: Option<(Bpm, Instant)>,
    taken: Option<Instant>,
    /// Beats that the song is ahead of the session, over all rounds of a loop.
    align: Option<f64>,
    glide: Option<Rail>,
    /// Of the playback before it on the same device.
    before: Option<Rail>,
    looked: Option<Instant>,
    /// Smoothed distance from the others in seconds. Positive is ahead.
    pub off: Option<f64>,
    /// The song has another tempo than the session here.
    pub apart: bool,
    /// Instruments outside of the program still play what was before.
    turning: Option<Turn>,
    /// Playback before the one that is heard, until it has faded out.
    pub fading: Vec<Playback>,
    /// The song has changed once more since. That is heard once they are gone.
    again: bool,
    /// Seconds that getting another playback ready takes.
    prepare: f64,
    /// Whether it played at the last look, and with which beat of the session
    /// it began.
    played: bool,
    began: Option<f64>,
    /// The song has come to its end by itself.
    pub ended: bool,
    /// The last change of the common transport that was dealt with, and in
    /// which session.
    heard: Option<(u64, Stamp)>,
    /// Others are starting with this beat.
    called: Option<f64>,
    /// The next playback is heard from this moment on.
    pub begin: Option<Instant>,
    /// What cannot be done now.
    pub waits: Option<&'static str>,
}
impl Meet {
    pub fn on(&self) -> bool {
        self.link.is_some()
    }
    pub fn joined(&self) -> bool {
        self.link.is_some() && self.view.joined()
    }
    /// Forget where playback was, not what was agreed on.
    fn still(&mut self) {
        (self.align, self.off) = (None, None);
        (self.glide, self.before) = (None, None);
        (self.looked, self.began, self.apart) = (None, None, false);
        self.again = false;
    }
}

/// Beats of the song at a performance frame, counting on over a loop.
pub(super) fn unrolled(map: &[Section], lap: Option<Lap>, start: u64, count: f64) -> f64 {
    let first = start as f64;
    if count < first {
        // It has not begun yet. Its first tempo leads up to it.
        let place = lap.map_or(start, |l| l.timeline(start));
        let speed = tempo::at(map, place).speed(place as f64);
        return unrolled(map, lap, start, first) + (count - first) * speed / 60. / RATE as f64;
    }
    let Some(lap) = lap else {
        return beats(map, count);
    };
    let whole = count as u64;
    let place = lap.timeline(whole);
    let rounds = (whole - place) / lap.len().max(1);
    let round = beats(map, lap.to as f64) - beats(map, lap.from as f64);
    beats(map, place as f64 + count.fract()) + rounds as f64 * round
}
/// Width of a grid in beats, where a bar has so many.
fn width(q: Quantum, bar: f64) -> f64 {
    match q {
        Quantum::Bar => bar,
        Quantum::Bars2 => 2. * bar,
        Quantum::Bars4 => 4. * bar,
        Quantum::Bars8 => 8. * bar,
        q => q.sixteenths(4) as f64 / 4.,
    }
}
/// The first beat of the session at or after `from` that is `phase` beats
/// behind a line of a grid.
pub(super) fn next(time: &Timeline, from: f64, step: f64, phase: f64) -> f64 {
    let line = time.line as f64 / BEAT as f64;
    let wait = (phase - (from - line)).rem_euclid(step);
    // A line that has just been reached is not missed for rounding.
    from + if step - wait < 1e-6 { 0. } else { wait }
}

impl Studio {
    /// Tempo, bars and beat of the song, for a session that begins with it.
    fn meet_first(&self, now: f64) -> Timeline {
        let s = self.time_base();
        let here = s.section(self.cursor);
        Timeline {
            bpm: here.bpm_at(self.cursor),
            bar: (here.measure() * BEAT as f64).round() as u32,
            at: now as i64,
            ..Timeline::default()
        }
    }
    /// Others may start the song or set its tempo at any time, so the program
    /// has to look and show it also while nothing happens here.
    pub fn in_session(&self) -> bool {
        self.sync.meet.on()
    }
    pub(in crate::studio) fn meet_open(&mut self) -> Result<()> {
        #[cfg(not(test))]
        let (reach, place) = (self.sync.prefs.reach, Place::default());
        // Tests stay within this computer, away from anything that runs on it.
        #[cfg(test)]
        let (reach, place) = (
            Reach::Computer,
            Place {
                ports: super::net::free_ports(),
                ..Place::default()
            },
        );
        self.meet_open_at(reach, &place)
    }
    pub(in crate::studio) fn meet_open_at(&mut self, reach: Reach, place: &Place) -> Result<()> {
        // Sockets first, so that nothing is lost if they cannot be had.
        self.meet_close();
        let base = Instant::now();
        let link = Link::open(reach, place, self.meet_first(0.), base)?;
        self.meet_with(link);
        Ok(())
    }
    /// Take part through this link.
    pub(in crate::studio) fn meet_with(&mut self, link: Link) {
        let old = std::mem::take(&mut self.sync.meet);
        self.sync.meet = Meet {
            link: Some(link),
            played: self.play.is_some(),
            fading: old.fading,
            ..Meet::default()
        };
        self.meet_flags();
    }
    pub(in crate::studio) fn meet_close(&mut self) {
        let old = std::mem::take(&mut self.sync.meet);
        self.sync.meet.fading = old.fading;
        if old.link.is_some() && !self.following() {
            if let Some(p) = &self.play {
                p.steer(0.);
            }
        }
    }
    fn meet_flags(&self) {
        let Some(link) = &self.sync.meet.link else {
            return;
        };
        let flags = Flags {
            together: self.sync.prefs.together,
            mapped: !self.now.session.one_tempo(),
            playing: self.play.is_some(),
        };
        link.act(self.moment(), |m, now| m.flags(now, flags));
    }
    /// Whether the session follows this copy now.
    fn meet_leads(&self) -> bool {
        let meet = &self.sync.meet;
        meet.view.members < 2 || meet.view.leads()
    }

    /// When the next playback has to be heard. May move the playhead by less
    /// than a bar, where a start does not wait for a line.
    /// Nothing moves the playhead if it is `fixed`.
    pub(in crate::studio) fn meet_start(&mut self, intro: u64, fixed: bool) -> Option<Begin> {
        let now = self.moment();
        self.sync.meet.still();
        let called = self.sync.meet.called.take();
        if self.following() {
            let at = self.sync.meet.begin.take();
            return at.filter(|_| intro == 0).map(Begin::At);
        }
        // Whoever is to hear of it before it is heard needs that time.
        let early = self.sync_early();
        let alone = (early > 0.).then(|| Begin::After(Duration::from_secs_f64(early)));
        let Some(link) = &self.sync.meet.link else {
            return alone;
        };
        let view = link.view(now);
        self.sync.meet.view = view;
        if !view.joined() || view.members < 2 {
            return alone;
        }
        let ready = if self.sync.prefs.together {
            READY
        } else {
            SOON
        };
        let ready = ready.max(self.sync.meet.prepare * 1.5) + early;
        // The count-in comes before the first beat.
        let intro = intro as f64 / RATE as f64;
        let early = link.clock(now) + (ready + intro) * 1e6;
        let s = &self.now.session;
        let map = s.sections();
        let q = s.launch_quantum();
        let at_once = q == Quantum::Off;
        let own = beats(&map, self.cursor as f64);
        let bar = view.timeline.bar();
        // Its bars are those of the others, however finely clips are launched.
        let q = if width(q, bar) < bar { Quantum::Bar } else { q };
        let line = tempo::last_line(&map, self.cursor, |s| q.quarters(s).max(1.));
        let phase = own - beats(&map, line as f64);
        let beat = if let Some(beat) = called {
            // The others begin with the beat they said, or with the first one
            // after it that is as far from a line as the playhead here.
            let beat = next(&view.timeline, beat, bar, phase);
            // Who hears of it too late comes in where it would be by now.
            let soon = link.clock(now) + self.sync.meet.ready() * 1e6 + intro * 1e6;
            let missed = (view.beat(soon) - beat).max(0.).ceil();
            let to = frame_of(&map, own + missed).round() as u64;
            let lap = s.lap();
            let looped = self.looping && self.cursor < lap.to;
            let end = if looped { lap.to } else { s.end() };
            if !fixed && to < end {
                self.cursor = to;
                beat + missed
            } else {
                beat + (missed / bar).ceil() * bar
            }
        } else if at_once && !fixed {
            let from = view.beat(early);
            // Go on from the part of the bar that the others are at.
            let there = next(&view.timeline, from, bar, phase);
            let to = frame_of(&map, own + (from - there).rem_euclid(bar)).round() as u64;
            if to < s.end() {
                self.cursor = to;
            }
            from
        } else {
            next(&view.timeline, view.beat(early), width(q, bar), phase)
        };
        let own = beats(&map, self.cursor as f64);
        let meet = &mut self.sync.meet;
        meet.align = Some(own - beat);
        meet.began = Some(beat);
        let link = meet.link.as_ref()?;
        Some(Begin::At(link.moment(view.when(beat) - intro * 1e6)))
    }

    /// Once per refresh.
    pub(in crate::studio) fn meet_tick(&mut self) -> Result<()> {
        self.meet_faded();
        self.meet_again()?;
        let now = self.moment();
        self.meet_turn(now);
        let Some(link) = &self.sync.meet.link else {
            return Ok(());
        };
        let before = self.sync.meet.view;
        self.sync.meet.view = link.view(now);
        let view = self.sync.meet.view;
        if !view.joined() {
            return Ok(());
        }
        if before.session != view.session {
            // Whatever was said before we came does not start anything.
            self.sync.meet.heard = Some((view.session, view.transport.stamp));
            self.status = match view.members {
                0 | 1 => say("Shared session   •   Nobody else is here yet").into(),
                n => said!(
                    "Joined a shared session of {n} at {bpm} BPM",
                    n,
                    bpm = view.timeline.bpm
                ),
            };
        }
        self.meet_flags();
        self.meet_transport(now)?;
        self.meet_lead();
        self.meet_tempo(now)?;
        self.meet_stay(now)
    }
    /// Let instruments outside of the program go on with the playback that is
    /// about to be heard.
    fn meet_turn(&mut self, now: Instant) {
        let Some(turn) = self.sync.meet.turning else {
            return;
        };
        let count = |p: &Playback| {
            let c = p.clock();
            c.count_at(now)
                .is_none_or(|n| n > c.start as f64 - 0.02 * RATE as f64)
        };
        if self.play.as_ref().is_none_or(count) {
            self.sync.meet.turning = None;
            if let Some(p) = &self.play {
                self.control.external.go_on(p.clock(), turn);
            }
        }
    }
    /// Take apart what is not heard any more.
    fn meet_faded(&mut self) {
        if self.sync.meet.fading.is_empty() {
            return;
        }
        let gone = self.play.as_mut().map_or(usize::MAX, Playback::faded);
        let gone = gone.min(self.sync.meet.fading.len());
        self.sync.meet.fading.drain(..gone);
    }
    /// Go on with what was changed while the change before it was fading in.
    fn meet_again(&mut self) -> Result<()> {
        if !self.sync.meet.again || !self.sync.meet.fading.is_empty() {
            return Ok(());
        }
        self.sync.meet.again = false;
        if self.play.is_some() && !self.go_on(None)? {
            let waits = self.live.running && !self.meet_bound();
            if waits && self.play.as_ref().is_some_and(|p| !p.done()) {
                self.sync.meet.again = true;
                return Ok(());
            }
            self.pause()?;
            self.start_playing()?;
        }
        Ok(())
    }
    /// Start and stop with the others, and tell them.
    fn meet_transport(&mut self, now: Instant) -> Result<()> {
        let playing = self.play.is_some();
        let meet = &mut self.sync.meet;
        let ended = std::mem::take(&mut meet.ended);
        let view = meet.view;
        let was = std::mem::replace(&mut meet.played, playing);
        let new = meet.heard != Some((view.session, view.transport.stamp));
        meet.heard = Some((view.session, view.transport.stamp));
        if !self.sync.prefs.together {
            return Ok(());
        }
        let Some(link) = &meet.link else {
            return Ok(());
        };
        if was != playing {
            // A song that is over does not stop the others.
            if playing || !ended {
                let clock = link.clock(now);
                let beat = meet.began.filter(|_| playing);
                let beat = beat.unwrap_or(view.beat(clock));
                link.act(now, |m, now| m.transport(now, playing, beat));
                let view = link.view(now);
                meet.heard = Some((view.session, view.transport.stamp));
                meet.view = view;
            }
            return Ok(());
        }
        if !new || view.transport.stamp.by == view.me || playing == view.transport.playing {
            return Ok(());
        }
        if view.transport.playing {
            if self.capturing() || self.now.session.tracks.is_empty() {
                return Ok(());
            }
            self.sync.meet.called = Some(view.transport.beat as f64 / BEAT as f64);
            let origin = self.cursor;
            self.start_playing()?;
            self.sync.meet.called = None;
            self.manners.origin = Some(origin);
            self.status = say("Playing with the others").into();
        } else {
            if self.recording() {
                self.tape_end()?;
            } else {
                self.pause_here()?;
            }
            self.status = say("Stopped with the others").into();
        }
        self.sync.meet.played = self.play.is_some();
        Ok(())
    }
    /// Take the lead or let go of it.
    fn meet_lead(&mut self) {
        let mapped = !self.now.session.one_tempo();
        let view = self.sync.meet.view;
        let playing = self.play.is_some();
        let lead = playing
            && if self.following() {
                // The session goes with whatever this copy follows.
                true
            } else {
                mapped
                    && match self.sync.prefs.leading {
                        Leading::Automatic => !view.led(),
                        Leading::Here => true,
                        Leading::Others => false,
                    }
            };
        if lead == view.leads() {
            return;
        }
        // Who was asked to lead takes over once, not again and again from
        // another one that was asked to as well.
        let fresh = self.sync.meet.looked.is_none() || !view.led();
        let now = self.moment();
        if let Some(link) = self.sync.meet.link.as_ref().filter(|_| !lead || fresh) {
            link.act(now, |m, now| m.lead(now, lead));
            self.sync.meet.view = link.view(now);
        }
    }
    /// Lead at once, because someone asked for it.
    pub(in crate::studio) fn meet_claim(&mut self) {
        let mapped = !self.now.session.one_tempo();
        let now = self.moment();
        if let Some(link) = self.sync.meet.link.as_ref().filter(|_| mapped) {
            if self.play.is_some() && self.sync.prefs.leading == Leading::Here {
                link.act(now, |m, now| m.lead(now, true));
                self.sync.meet.view = link.view(now);
            }
        }
    }
    /// The session goes on in the tempo of this song from now on, if somebody
    /// has set another one here. False if it does not.
    fn meet_say(&mut self, now: Instant) -> bool {
        let own = self.time_base().bpm;
        let one = self.now.session.one_tempo() && !self.following();
        let meet = &mut self.sync.meet;
        let Some(link) = meet.link.as_ref().filter(|_| one && meet.view.joined()) else {
            return false;
        };
        if meet.agreed.is_none_or(|a| a == own) || !link.act(now, |m, now| m.tempo(now, own)) {
            return false;
        }
        let view = link.view(now);
        (meet.agreed, meet.view) = (Some(own), view);
        true
    }
    /// One tempo for the song and the session.
    fn meet_tempo(&mut self, now: Instant) -> Result<()> {
        let waited = self.sync.meet.waits.take();
        if !self.now.session.one_tempo() || self.following() {
            self.sync.meet.agreed = None;
            return Ok(());
        }
        let own = self.time_base().bpm;
        let mut refused = false;
        let meet = &mut self.sync.meet;
        let theirs = meet.view.timeline.bpm;
        if own == theirs {
            (meet.agreed, meet.coming) = (Some(own), None);
            return Ok(());
        }
        if meet.agreed.is_some_and(|a| a != own) {
            // Somebody has set it here.
            if self.meet_say(now) {
                return Ok(());
            }
            self.status = say("Another song with a tempo map leads the session").into();
            self.sync.meet.agreed = Some(theirs);
            refused = true;
        }
        let meet = &mut self.sync.meet;
        // Along a curve there is another one all the time. A song in one tempo
        // follows it in steps, a beat apart or once it stays.
        let since = match meet.coming {
            Some((bpm, since)) if bpm == theirs => since,
            _ => now,
        };
        meet.coming = Some((theirs, since));
        if meet.view.led() {
            let still = now.saturating_duration_since(since).as_secs_f64() > 0.4;
            let beat = 60. / theirs.f64();
            let last = meet.taken.map(|t| now.saturating_duration_since(t));
            let due = last.is_none_or(|t| t.as_secs_f64() >= beat);
            let far = (theirs.f64() / own.f64() - 1.).abs() > audio::STEER * 0.6;
            if !(still || due && far) {
                return Ok(());
            }
        }
        if self.capturing() || self.master_rolling() {
            self.meet_waits(waited, "Another tempo waits until the recording ends");
            return Ok(());
        }
        if self.live.running && self.tempo_bound().is_some() {
            self.meet_waits(waited, "Another tempo waits until the performance ends");
            return Ok(());
        }
        if self.holding() {
            let why = match self.envelope_writing() {
                true => "Another tempo waits until no more curves are written",
                false => "Another tempo waits until you let go",
            };
            self.meet_waits(waited, why);
            return Ok(());
        }
        self.sync.meet.agreed = Some(theirs);
        self.sync.meet.taken = Some(now);
        self.tempo_taken(theirs)?;
        self.status = match refused {
            true => said!("Another song with a tempo map leads the session, at {theirs} BPM", theirs),
            false => said!("The session is at {theirs} BPM now", theirs),
        };
        Ok(())
    }

    /// Say once why the tempo of the session is not taken over yet.
    fn meet_waits(&mut self, before: Option<&'static str>, why: &'static str) {
        if before != Some(why) {
            self.status = why.into();
        }
        self.sync.meet.waits = Some(why);
    }

    /// Performance frame that is at the speakers at some moment.
    pub(super) fn meet_heard(&mut self, at: Instant) -> Option<f64> {
        let heard = self.play.as_ref()?.clock().heard()?;
        let meet = &mut self.sync.meet;
        let before = meet.before.take();
        let glide = &mut meet.glide;
        let glide = glide.get_or_insert_with(|| before.unwrap_or_else(|| Rail::new(heard)));
        glide.update(heard);
        Some(glide.frame_at(at))
    }
    /// Stay on the beat, or give it.
    fn meet_stay(&mut self, now: Instant) -> Result<()> {
        if self.sync.meet.again {
            // What plays is not the song as it is now.
            return Ok(());
        }
        let Some(count) = self.meet_heard(now) else {
            if self.play.is_none() {
                self.sync.meet.off = None;
            }
            return Ok(());
        };
        let taking = self.capturing();
        let Some(p) = &self.play else { return Ok(()) };
        let clock = p.clock();
        let meet = &mut self.sync.meet;
        let since = |t: Instant| now.saturating_duration_since(t).as_secs_f64();
        if meet.looked.is_some_and(|t| since(t) < LOOK) || count < clock.start as f64 {
            return Ok(());
        }
        meet.looked = Some(now);
        let Some(link) = &meet.link else {
            return Ok(());
        };
        let (view, micros) = (meet.view, link.clock(now));
        let ours = unrolled(&clock.sections, clock.lap, clock.start, count);
        let place = clock.timeline(count.max(0.) as u64);
        let here = *tempo::at(&clock.sections, place);
        let own = here.speed(place as f64);
        let align = *meet.align.get_or_insert_with(|| {
            // It was playing before it joined. Alone, its beats are those of
            // the session. With others, the nearest one of theirs is meant.
            match view.members {
                0 | 1 => 0.,
                _ => (ours - view.beat(micros)).round(),
            }
        });
        let off = (ours - align - view.beat(micros)) * 60. / own;
        if self.following() || self.meet_leads() {
            let meet = &mut self.sync.meet;
            (meet.off, meet.apart) = (None, false);
            let bpm = here.bpm_at(place);
            let bar = (here.measure() * BEAT as f64).round() as u32;
            let last = tempo::last_line(&clock.sections, place, Section::measure);
            let line = beats(&clock.sections, last as f64) - beats(&clock.sections, place as f64);
            let line = ours + line - align;
            let phase = (view.timeline.line as f64 / BEAT as f64 - line).rem_euclid(here.measure());
            let same = phase.min(here.measure() - phase) < 0.01 && view.timeline.bar == bar;
            if bpm != view.timeline.bpm || off.abs() > CLOSE || !same {
                let new = Timeline {
                    bpm,
                    bar,
                    line: match same {
                        true => view.timeline.line,
                        false => (line * BEAT as f64).round() as i64,
                    },
                    at: micros.round() as i64,
                    beat: ((ours - align) * BEAT as f64).round() as i64,
                    ..Timeline::default()
                };
                if let Some(link) = &meet.link {
                    link.act(now, |m, now| m.publish(now, new));
                    meet.view = link.view(now);
                }
                if self.now.session.one_tempo() {
                    self.sync.meet.agreed = Some(bpm);
                }
            }
            if !self.following() {
                if let Some(p) = &self.play {
                    p.steer(0.);
                }
            }
            return Ok(());
        }
        let theirs = view.timeline.bpm.f64();
        let faster = theirs / own - 1.;
        let meet = &mut self.sync.meet;
        if taking {
            // A take is as long as what it was played to.
            p.steer(0.);
            meet.off = Some(off);
            return Ok(());
        }
        if faster.abs() > audio::STEER * 0.75 {
            // A new tempo is on its way, or the song has a map of its own.
            p.steer(0.);
            meet.apart = !self.now.session.one_tempo();
            meet.off = None;
            if meet.apart {
                // Once the two are the same again, any beat is as good.
                meet.align = None;
            }
            return Ok(());
        }
        meet.apart = false;
        let smooth = meet.off.map_or(off, |was| was + (off - was) * 0.2);
        meet.off = Some(smooth);
        let idle = faster == 0. && smooth.abs() < CLOSE && meet.fading.is_empty();
        let steer = faster - smooth / CATCH;
        p.steer(if idle { 0. } else { steer });
        // While the last one fades out, the next one is still settling.
        let far = smooth.abs() > JUMP && off.abs() > JUMP;
        if !far || self.live.running || !meet.fading.is_empty() || self.hosted_held() {
            return Ok(());
        }
        let ahead = self.sync.meet.ready() + self.sync_early() + 0.02;
        let ready = view.beat(micros + ahead * 1e6);
        let bar = next(&view.timeline, ready, view.timeline.bar(), 0.);
        let beat = match (bar - ready) * 60. / theirs > PATIENCE {
            true => next(&view.timeline, ready, 1., 0.),
            false => bar,
        };
        if !self.go_on(Some(beat))? {
            return Ok(());
        }
        self.status = said!(
            "{smooth:+.0} ms from the session   •   Back on the beat",
            smooth = smooth * 1e3
        );
        Ok(())
    }

    /// Whether something is under way that belongs to the playback that runs.
    fn meet_bound(&self) -> bool {
        let live = &self.live;
        let taken = live.take.is_some() || live.overdubbing();
        self.capturing() || self.master_rolling() || live.running && live.capture || taken
    }
    /// Go on with the song as it is now on the same device, without a gap: from
    /// a beat of the session, or as soon as that can be. False if playback has
    /// to start again instead.
    pub(in crate::studio) fn go_on(&mut self, beat: Option<f64>) -> Result<bool> {
        if self.meet_bound() {
            return Ok(false);
        }
        let hosted = self.hosted_leave();
        let now = self.moment();
        if self.meet_heard(now).is_none() || self.now.session.tracks.is_empty() {
            return Ok(false);
        }
        // Ports that hear of it before it is heard need that time as well.
        let early = self.sync_early();
        let Some(p) = &self.play else {
            return Ok(false);
        };
        if p.done() || p.counting() > 0 {
            return Ok(false);
        }
        let clock = p.clock();
        let meet = &self.sync.meet;
        let (Some(glide), view) = (&meet.glide, meet.view) else {
            return Ok(false);
        };
        // The moment at which the first frame of the new one is heard.
        let link = meet.link.as_ref().filter(|_| view.joined());
        let at = match (beat, link) {
            (Some(beat), Some(link)) => link.moment(view.when(beat)),
            // What is on its way to the speakers has been given away already.
            _ => {
                let late = clock.ahead();
                now + Duration::from_secs_f64(meet.ready() + late + early)
            }
        };
        let count = glide.frame_at(at);
        if count < clock.start as f64 {
            // The one that plays now has not even begun.
            return Ok(false);
        }
        let old = unrolled(&clock.sections, clock.lap, clock.start, count);
        let own = self.following() || self.meet_leads();
        let led = self.follow_beat(at);
        let theirs = match (link, meet.align) {
            (Some(link), Some(align)) if !own => {
                Some((view.beat(link.clock(at)), align)).map(|(b, a)| (b, b + a))
            }
            _ => None,
        };
        // The beat of the song by then, and its place in it.
        let (their, mut to) = theirs.map_or((None, old), |(b, to)| (Some(b), to));
        let rounds = clock.lap.map_or(0., |lap| {
            let round =
                beats(&clock.sections, lap.to as f64) - beats(&clock.sections, lap.from as f64);
            let whole = count.max(0.) as u64;
            (whole - lap.timeline(whole)) as f64 / lap.len() as f64 * round
        });
        if let Some(beat) = led {
            to = beat;
        } else if theirs.is_none() {
            // Without others it goes on where the old tempo has got to.
            to -= rounds;
        }
        // What was launched comes as much closer to the beat of the others.
        let slip = to - (old - rounds);
        let slip = slip - slip.round();
        let s = &self.now.session;
        let map = s.sections();
        let mut frame = frame_of(&map, to).round();
        if self.looping {
            let lap = s.lap();
            if frame >= lap.to as f64 {
                let (a, b) = (beats(&map, lap.from as f64), beats(&map, lap.to as f64));
                to = a + (to - b).rem_euclid(b - a);
                frame = frame_of(&map, to).round();
            }
        }
        let lead = audio::BLEND as f64;
        // Clips that were launched go on behind the end of the song.
        let over = frame >= s.end() as f64 && (self.looping || !self.live.running);
        if frame < lead || over {
            return Ok(false);
        }
        let begun = Instant::now();
        let alone = self.lanes_heard()?;
        let s = alone.as_ref().unwrap_or(&self.now.session);
        let roll = audio::takes::Roll {
            click: self.control.click,
            beat: self.phones.beat,
            live: self.hand_tracks(),
            slip,
            ..Default::default()
        };
        let (start, looping) = ((frame - lead) as u64, self.looping);
        let Some(p) = &mut self.play else {
            return Ok(false);
        };
        let next = p
            .hand_over(s, start, looping, None, roll, count - lead)
            .context("Check the audio output")?;
        let Some(next) = next else {
            return Ok(false);
        };
        self.live.listen(p);
        let took = begun.elapsed().as_secs_f64();
        #[cfg(test)]
        if let Some(desk) = &mut self.live.desk {
            let out = desk.last_mut().map(audio::simulated::Output::take);
            desk.extend(out);
        }
        let old = std::mem::replace(p, next);
        self.sync.go_on(p.clock());
        // Devices in the chains and the clock of this page agree about whether
        // that is another place.
        let first = p.clock().start as i64;
        let turn = Turn {
            shift: first - (count - lead).round() as i64,
            start: first,
            same: stays(&clock, count, &p.clock(), frame),
        };
        let meet = &mut self.sync.meet;
        meet.fading.push(old);
        // One that never came to be heard adds to it.
        let before = meet.turning.take();
        let turn = before.map_or(turn, |b| Turn {
            shift: b.shift + turn.shift,
            same: b.same && turn.same,
            ..turn
        });
        (meet.turning, meet.again) = (Some(turn), false);
        meet.prepare = took.max(meet.prepare * 0.8).min(2.);
        // It is the same device, so what is known about that stays true.
        (meet.before, meet.off, meet.looked) = (meet.glide.take(), None, Some(now));
        if meet.align.is_some() {
            meet.align = their.map(|b| to - b).or(meet.align);
        }
        if let Some(p) = &self.play {
            p.click(self.control.click);
            self.listening_play(p);
        }
        match &self.play {
            Some(p) if self.live.running => self.live.turn_over(p, &self.now.session),
            _ => self.live.base = Some(self.now.session.clone()),
        }
        // What is written to a curve goes on being written.
        self.hold_on();
        self.hosted_arrive(hosted);
        self.midi.idle_cue = None;
        Ok(true)
    }
    /// The song has changed in a way that needs another playback, such as its
    /// tempo. True if one goes on in place of the old one.
    pub(in crate::studio) fn meet_rebuild(&mut self) -> Result<bool> {
        // The beats of the new tempo count from now, not from the next refresh.
        self.meet_say(self.moment());
        let mut on = self.go_on(None)?;
        let soon = !self.sync.meet.fading.is_empty() || self.live.running;
        if !on && soon && !self.meet_bound() {
            // Several changes within a moment. The last one counts. What was
            // launched waits for a moment at which it can go on.
            (on, self.sync.meet.again) = (true, true);
        }
        if on {
            // The playhead went with the change already.
            self.time_resume();
        }
        Ok(on)
    }
}
impl Meet {
    /// Seconds until another playback can be heard.
    pub fn ready(&self) -> f64 {
        self.prepare * 1.5 + 0.06
    }
    /// Performance frame at the speakers, by what was last told of it.
    pub fn count_at(&self, at: Instant) -> Option<f64> {
        self.glide.as_ref().map(|g| g.frame_at(at))
    }
}

pub(crate) const fn reach_name(r: Reach) -> &'static str {
    match r {
        Reach::Computer => "This computer",
        Reach::Network => "Local network",
    }
}

#[cfg(test)]
#[path = "meet_tests.rs"]
mod tests;
