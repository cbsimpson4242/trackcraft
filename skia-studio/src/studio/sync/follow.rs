// SPDX-License-Identifier: GPL-3.0-or-later
//! Following another device: its clock, its transport, or its time code.
//!
//! A clock counts beats. With its start, stop and song position it says where
//! in the song it is, and its smoothed tempo sets that of the song. Time code
//! counts seconds, so it says nothing about the tempo, and the tempo map of the
//! song decides which bar a moment is in. Where a port gives both, time code
//! leads.
//!
//! Playback begins with the very frame that is due, and from then on runs a
//! very little faster or slower to stay with the other device. Only when that
//! has got further away than speed can make up for soon, playback goes on from
//! another place, faded over.
use super::{
    code::{Chase, Rate, Stamp, Tape, Word},
    filter::{self, Line},
    *,
};
use serde::{Deserialize, Serialize};

/// What is taken from another device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Follow {
    #[default]
    Both,
    Tempo,
    Position,
}
impl Follow {
    pub const ALL: [Self; 3] = [Self::Both, Self::Tempo, Self::Position];
    pub fn name(self) -> &'static str {
        match self {
            Self::Both => "Tempo and position",
            Self::Tempo => "Tempo",
            Self::Position => "Position",
        }
    }
}

/// Further away than this, in seconds, playback goes on from another place.
const FAR: f64 = 0.05;
/// The same right after a start, when little was known of the clock.
const FRESH: f64 = 0.012;
/// Seconds between two looks at both clocks.
const LOOK: f64 = 0.1;
/// Seconds that starting takes at least.
const READY: f64 = 0.06;
/// Playback is made ready this many seconds before the song begins.
const AHEAD: f64 = 1.;

/// Frames that are missed for a moment by a computer that is busy. A time code
/// takes two to be read.
const BLINK: u32 = 2;

/// What another device wants the transport to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Cue {
    /// Play from this many beats into the song.
    Play(f64),
    Stop,
}
/// The state of another device, from its messages and their times.
pub(in crate::studio) struct Follower {
    pub(super) what: Follow,
    pub(super) way: Way,
    pub(super) tape: Tape,
    /// Frames of time code that may be missing.
    pub(super) dropout: u32,

    line: Line,
    /// Ticks since the first one, and those in a row that do not fit.
    ticks: f64,
    odd: usize,
    /// The last tempo there was enough history for.
    steady: Option<f64>,
    running: bool,
    /// Ticks since the song's start that the last tick stands for. The first
    /// tick after a start is the beat itself.
    count: u64,
    fresh: bool,
    /// Beats to go to while nothing plays.
    located: Option<f64>,

    pub(super) chase: Chase,
    /// There has been time code, and when it was last known where that is.
    coded: bool,
    known: Option<Instant>,
    /// Playback runs because of it, or was stopped here in spite of it.
    holds: bool,
    held: bool,
    /// The last one it stood still at.
    stood: Option<Stamp>,

    /// Smoothed distance in seconds that this transport is ahead by.
    pub(super) off: Option<f64>,
    tries: u8,
    checked: Option<Instant>,
}
impl Default for Follower {
    fn default() -> Self {
        Self::new(Follow::Both, Way::default(), Tape::default(), 0)
    }
}
impl Follower {
    /// This many ticks are one tempo, and not one in between.
    const SURE: usize = 36;
    pub fn new(what: Follow, way: Way, tape: Tape, dropout: u32) -> Self {
        Self {
            what,
            way,
            tape,
            dropout,
            line: Line::new(filter::TICKS),
            ticks: 0.,
            odd: 0,
            steady: None,
            running: false,
            count: 0,
            fresh: false,
            located: None,
            chase: Chase::new(tape.rate),
            coded: false,
            known: None,
            holds: false,
            held: false,
            stood: None,
            off: None,
            tries: 0,
            checked: None,
        }
    }
    pub(super) fn feed(&mut self, at: Instant, beat: Beat) -> Option<Cue> {
        // A message stands for what is to be heard so much later here.
        let at = self.way.later(at);
        let moves = self.way.transport && self.what != Follow::Tempo;
        match beat {
            Beat::Quarter(byte) => self.code(at, Word::Piece(byte)),
            Beat::Code(all) => self.code(at, Word::Whole(all)),
            Beat::Tick if !self.way.clock => {}
            Beat::Position(_) | Beat::Start | Beat::Continue | Beat::Stop if !moves => {}
            Beat::Position(step) => {
                self.count = step as u64 * PER_STEP;
                self.fresh = true;
                self.located = Some(self.count as f64 / PPQN);
            }
            Beat::Start => {
                (self.count, self.fresh, self.running) = (0, true, true);
                return self.untimed();
            }
            Beat::Continue => {
                self.running = true;
                return self.untimed();
            }
            Beat::Stop => {
                // A position may follow. Until then it waits where it is.
                let was = std::mem::take(&mut self.running);
                if was && !self.fresh {
                    self.count += 1;
                    self.fresh = true;
                }
                return was.then_some(Cue::Stop);
            }
            Beat::Tick => {
                self.time(at);
                if !self.running {
                    return None;
                }
                if std::mem::take(&mut self.fresh) {
                    return Some(Cue::Play(self.count as f64 / PPQN));
                }
                self.count += 1;
            }
        }
        None
    }
    /// Without ticks to come, a start is one at once.
    fn untimed(&mut self) -> Option<Cue> {
        let now = !self.way.clock && std::mem::take(&mut self.fresh);
        now.then_some(Cue::Play(self.count as f64 / PPQN))
    }
    fn time(&mut self, at: Instant) {
        if let (Some(period), Some(last)) = (self.line.period(), self.line.last()) {
            let gap = at.saturating_duration_since(last).as_secs_f64();
            // One late reading is noise. Several are another tempo.
            self.odd = if (gap / period - 1.).abs() > 0.25 {
                self.odd + 1
            } else {
                0
            };
            if self.odd > 3 || gap > 1. {
                self.line.clear();
                (self.odd, self.steady) = (0, None);
            }
        }
        self.ticks += 1.;
        self.line.add(at, self.ticks);
        if self.line.len() > PPQN as usize {
            self.steady = self.line.tempo().map(|p| 60. / PPQN / p);
        }
    }
    fn code(&mut self, at: Instant, word: Word) {
        if self.way.code {
            self.coded = true;
            // Wherever it is now, it is followed there.
            self.held &= !self.chase.feed(at, word);
        }
    }
    /// Time code leads, and not the clock.
    pub(super) fn by_code(&self) -> bool {
        self.way.code && self.coded
    }
    /// The tempo, once there has been a beat of it. While a new tempo is made
    /// out it is still the one before.
    pub fn bpm(&self) -> Option<f64> {
        self.steady
    }
    /// The tempo of the last beat and a half or more, so not one in between.
    fn settled(&self) -> Option<f64> {
        self.steady.filter(|_| self.line.len() >= Self::SURE)
    }
    /// Seconds by which single messages miss their place.
    pub(super) fn jitter(&self) -> Option<f64> {
        match self.by_code() {
            true => self.chase.speed().map(|_| self.chase.jitter()),
            false => self.steady.map(|_| self.line.jitter()),
        }
    }
    /// The tempo another device is most likely set to. A clock measures a
    /// little fast or slow, so what is close to a whole number is one.
    fn meant(bpm: f64) -> Option<Bpm> {
        let near = (bpm - bpm.round()).abs() < 0.03;
        let bpm = if near { bpm.round() } else { bpm };
        (20.0..=666.).contains(&bpm).then(|| Bpm::neat(bpm))
    }
    /// Beats from the song's start at some moment, while it runs.
    pub fn beat(&self, at: Instant) -> Option<f64> {
        if !self.running || self.fresh {
            return None;
        }
        let (now, _) = self.line.at(at)?;
        // Without new ticks it runs on for a beat at most.
        Some((self.count as f64 + (now - self.ticks).min(PPQN)) / PPQN)
    }
    /// Frames of the timeline by time code at some moment, while it is known.
    fn place(&self, at: Instant) -> Option<f64> {
        self.chase.frame(at).map(|f| self.tape.place(f))
    }
    /// How far the time code is, for people.
    pub(super) fn stamp(&self, at: Instant) -> Option<String> {
        let rate = self.chase.rate;
        match self.chase.frame(at).filter(|_| self.known.is_some()) {
            Some(f) => Some(Stamp::of(rate, f.floor() as i64).text(rate)),
            None => self.chase.parked.map(|s| s.text(rate)),
        }
    }
}

/// What the page and the transport show of another device.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Followed {
    pub code: bool,
    pub locked: bool,
    /// What it is doing.
    pub state: String,
}

impl Studio {
    pub(in crate::studio) fn following(&self) -> bool {
        self.sync.follower.is_some()
    }
    /// Another device sets the tempo, so nobody here does.
    pub(in crate::studio) fn tempo_led(&self) -> bool {
        let f = self.sync.follower.as_ref();
        f.is_some_and(|f| f.what != Follow::Position && !f.by_code())
    }
    pub(in crate::studio) fn follow_text(&self) -> String {
        let Some(f) = &self.sync.follower else {
            return say("Off").into();
        };
        let text = match f.by_code() {
            true => f.stamp(self.moment()),
            false => f.bpm().map(|b| told!("{b:.2} BPM", b)),
        };
        text.unwrap_or(say("Waiting").into())
    }
    /// How well that goes.
    pub(super) fn followed(&self) -> Option<Followed> {
        let f = self.sync.follower.as_ref()?;
        let now = self.moment();
        let code = f.by_code();
        let near = f.off.is_some_and(|s| s.abs() < 0.005);
        let playing = self.play.is_some();
        let state = if code {
            let place = f.known.and_then(|_| f.place(now));
            match place {
                None => say("Time code stands still").to_string(),
                Some(p) if p < 0. => {
                    told!("The song begins in {what:.1} s", what = -p / RATE as f64)
                }
                Some(p) if p >= self.now.session.end() as f64 => say("Past the end of the song").into(),
                Some(_) if f.held => say("Stopped here").into(),
                Some(_) if f.chase.silent(now) > 1.5 => say("Bridging a dropout").into(),
                Some(_) if f.what == Follow::Tempo => say("Speed only").into(),
                Some(_) if playing && near => say("Locked").into(),
                Some(_) => say("Catching up").into(),
            }
        } else {
            match f.bpm() {
                None => say("Waiting for a clock").to_string(),
                Some(_) if f.what == Follow::Tempo => say("Tempo only").into(),
                Some(_) if !f.running => say("Ready, stopped").into(),
                Some(_) if playing && near => say("Locked").into(),
                Some(_) => say("Catching up").into(),
            }
        };
        let tempo = f.what == Follow::Tempo || !code && !f.running;
        let locked = match code {
            true => f.known.is_some() && (near || tempo),
            false => f.settled().is_some() && (near || tempo),
        };
        Some(Followed {
            code,
            locked,
            state,
        })
    }
    pub(in crate::studio) fn follow_toggle(&mut self) -> Result<()> {
        if self.sync.follower.take().is_some() {
            if let Some(p) = &self.play {
                p.steer(0.);
            }
            for s in self.control.ports.setups.values_mut() {
                s.roles.clock_in = false;
            }
            self.control_store();
            self.status = say("Clock in off • the transport is its own again").into();
            return Ok(());
        }
        ensure!(
            !self.sync.enabled(),
            "Turn off the clock output first, or two clocks chase each other"
        );
        let ports = &self.control.ports;
        if ports.with_role(|r| r.clock_in).is_empty() {
            // From the port that the notes come from, as it always was.
            self.midi_ready()?;
            let ports = &mut self.control.ports;
            let first = ports.with_role(|r| r.notes).into_iter().next();
            let port = first.context("Choose a MIDI input on F4 first")?;
            ports.setup_mut(&port).roles.clock_in = true;
            self.control_store();
        }
        // Whatever came before is old news.
        self.midi_beats();
        self.follow_begin();
        self.status = match self.sync.follower.as_ref().map(|f| (f.way.code, f.what)) {
            Some((true, _)) => "Clock in on • time code or a clock of the MIDI input leads",
            Some((_, Follow::Tempo)) => "Clock in on • the tempo comes from the MIDI input",
            Some((_, Follow::Position)) => {
                "Clock in on • start, stop and position come from the MIDI input"
            }
            _ => "Clock in on • start, stop, tempo and position come from the MIDI input",
        }
        .into();
        Ok(())
    }
    pub(in crate::studio) fn follow_begin(&mut self) {
        let p = &self.sync.prefs;
        let way = self.follow_way();
        self.sync.follower = Some(Follower::new(p.follow, way, p.tape(), p.dropout));
    }
    /// How the port that leads is followed.
    fn follow_way(&self) -> Way {
        let lead = self.control.ports.with_role(|r| r.clock_in);
        let port = lead.first().and_then(|id| self.sync.prefs.ports.get(id));
        port.map(|p| p.from).unwrap_or_default()
    }
    /// The choices have changed.
    pub(super) fn follow_choose(&mut self) {
        let (way, p) = (self.follow_way(), &self.sync.prefs);
        let (what, tape, dropout) = (p.follow, p.tape(), p.dropout);
        let Some(f) = &mut self.sync.follower else {
            return;
        };
        if (f.way.clock, f.way.code) != (way.clock, way.code)
            || f.tape.rate != tape.rate
            || f.way.offset != way.offset
        {
            // What came before was measured differently.
            let running = (f.running, f.count, f.fresh);
            *f = Follower::new(what, way, tape, dropout);
            (f.running, f.count, f.fresh) = running;
        }
        (f.what, f.way, f.tape, f.dropout) = (what, way, tape, dropout);
    }
    pub(super) fn follow_tick(&mut self) -> Result<()> {
        if self.sync.follower.is_none() {
            return Ok(());
        }
        let beats = self.midi_beats();
        self.beats_stir(&beats);
        self.follow_beats(beats)
    }
    pub(in crate::studio) fn follow_beats(&mut self, beats: Vec<(Instant, Beat)>) -> Result<()> {
        let mut cue = None;
        for (at, beat) in beats {
            let Some(f) = self.sync.follower.as_mut() else {
                return Ok(());
            };
            // Only the last one still matters after a slow refresh.
            cue = f.feed(at, beat).or(cue);
        }
        let now = self.moment();
        self.meet_heard(now);
        if self.recording() || self.midi_recording() {
            // A take is as long as what it was played to.
            if let Some(p) = &self.play {
                p.steer(0.);
            }
            return Ok(());
        }
        if self.sync.follower.as_ref().is_some_and(Follower::by_code) {
            return self.follow_code(now);
        }
        match cue {
            Some(Cue::Stop) => {
                if self.play.is_some() {
                    self.pause()?;
                    // By now it is known better than when it started.
                    self.follow_tempo()?;
                    self.status = say("Stopped by the external clock").into();
                }
            }
            Some(Cue::Play(beat)) => {
                self.follow_tempo()?;
                if let Some(f) = &mut self.sync.follower {
                    f.tries = 0;
                }
                self.follow_locate(Some(beat))?;
            }
            None => self.follow_check(now)?,
        }
        let f = self.sync.follower.as_mut();
        let to = f
            .filter(|_| self.play.is_none())
            .and_then(|f| f.located.take());
        if let Some(beat) = to {
            // It says where it will go on.
            let map = self.now.session.sections();
            self.follow_park(frame_of(&map, beat));
        }
        Ok(())
    }
    /// The playhead goes where another device stands.
    fn follow_park(&mut self, place: f64) {
        let last = self.now.session.end().saturating_sub(1) as f64;
        self.cursor = place.clamp(0., last.max(0.)).round() as u64;
    }
    /// Take over the tempo. One that is only measured a little differently is
    /// the same, and a tempo curve stays. False if nothing changes.
    fn follow_tempo(&mut self) -> Result<bool> {
        let f = self.sync.follower.as_ref();
        let f = f.filter(|f| f.what != Follow::Position && !f.by_code());
        let Some(bpm) = f.and_then(Follower::bpm).and_then(Follower::meant) else {
            return Ok(false);
        };
        let own = self.now.session.bpm;
        if !self.now.session.one_tempo() || (bpm.f64() - own.f64()).abs() < 0.025 {
            return Ok(false);
        }
        if self.live.running && self.tempo_bound().is_some() {
            // What is being kept of a performance has one tempo.
            self.status = said!("External clock at {bpm} BPM, project at {own}", bpm, own);
            return Ok(false);
        }
        if self.holding() {
            // It comes as soon as the pointer lets go, or nothing is written.
            return Ok(false);
        }
        if self
            .wave
            .coming_tempo(self.now.id)
            .is_some_and(|r| r.session.bpm == bpm)
        {
            // Audio is on its way to that tempo.
            return Ok(false);
        }
        self.change(|s, _, _| {
            let one = tempo::Point {
                at: 0,
                bpm,
                ramp: false,
            };
            s.retime(&[one], &s.meters()).map(drop)
        })?;
        Ok(self.now.session.bpm == bpm)
    }
    /// Beats of the song where the other device is at some moment.
    pub(super) fn follow_beat(&self, at: Instant) -> Option<f64> {
        let f = self.sync.follower.as_ref()?;
        if f.what == Follow::Tempo {
            return None;
        }
        if !f.by_code() {
            return f.beat(at);
        }
        let place = f.place(at).filter(|p| *p >= 0.)?;
        Some(beats(&self.now.session.sections(), place))
    }
    /// The same place in a loop.
    fn follow_round(&self, frame: f64) -> f64 {
        let lap = self.now.session.lap();
        if !self.looping || frame < lap.to as f64 {
            return frame;
        }
        let whole = frame.max(0.) as u64;
        frame - (whole - lap.timeline(whole)) as f64
    }
    /// Seconds after which playback can be heard.
    fn follow_ready(&self) -> f64 {
        self.sync.meet.ready().max(READY)
    }
    /// Start playback where the other device is by then.
    fn follow_locate(&mut self, beat: Option<f64>) -> Result<()> {
        let now = self.moment();
        let map = self.now.session.sections();
        let ahead = self.follow_ready();
        let at = now + Duration::from_secs_f64(ahead);
        let frame = match (self.follow_beat(at), beat) {
            (Some(beat), _) => frame_of(&map, beat),
            // Its tempo is not known yet.
            (None, beat) => frame_of(&map, beat.unwrap_or(0.)) + ahead * RATE as f64,
        };
        let frame = self.follow_round(frame);
        if frame < 0. {
            return Ok(());
        }
        self.follow_start(frame, at)?;
        self.status = say("Following the external clock").into();
        Ok(())
    }
    /// Let the frame be heard at a moment.
    fn follow_start(&mut self, frame: f64, at: Instant) -> Result<()> {
        self.pause()?;
        ensure!(
            (frame as u64) < self.now.session.end(),
            "The external clock is past the end of this arrangement"
        );
        self.cursor = frame.round() as u64;
        self.sync.meet.begin = Some(at);
        let started = self.start_playing();
        // Another start is not meant for that moment.
        self.sync.meet.begin = None;
        started?;
        if let Some(f) = &mut self.sync.follower {
            (f.checked, f.off, f.holds, f.held) = (Some(at), None, true, false);
        }
        Ok(())
    }
    /// How far this copy is ahead of a place in seconds, at a moment.
    fn follow_apart(&self, place: f64, now: Instant) -> Option<f64> {
        let clock = self.play.as_ref()?.clock();
        let ours = self.sync.meet.count_at(now)?;
        if ours < clock.start as f64 {
            return None;
        }
        let mut off = ours - place;
        if let Some(lap) = clock.lap {
            // Round a loop only the distance within it counts.
            let lap = lap.len() as f64;
            off = (off + lap / 2.).rem_euclid(lap) - lap / 2.;
        }
        Some(off / RATE as f64)
    }
    /// Whether it is time to compare both clocks again.
    fn follow_due(&self, now: Instant) -> bool {
        let last = self.sync.follower.as_ref().and_then(|f| f.checked);
        self.sync.meet.fading.is_empty()
            && last.is_none_or(|t| now.saturating_duration_since(t).as_secs_f64() >= LOOK)
    }
    /// Compare both clocks and stay with the other one.
    fn follow_check(&mut self, now: Instant) -> Result<()> {
        if self.play.is_none() || !self.follow_due(now) {
            return Ok(());
        }
        let Some(f) = &mut self.sync.follower else {
            return Ok(());
        };
        let what = f.what;
        // While a new tempo is made out it goes on as before.
        let Some(bpm) = f.settled() else {
            return Ok(());
        };
        let theirs = match what {
            Follow::Tempo => None,
            _ => match f.beat(now) {
                Some(beat) => Some(beat),
                // It stands still, or did not say where it is.
                None => return Ok(()),
            },
        };
        let Some(clock) = self.play.as_ref().map(Playback::clock) else {
            return Ok(());
        };
        let place = match (theirs, self.sync.meet.count_at(now)) {
            (Some(beat), _) => frame_of(&clock.sections, beat),
            (None, Some(count)) => count,
            _ => return Ok(()),
        };
        let off = self.follow_apart(place, now);
        let Some(f) = &mut self.sync.follower else {
            return Ok(());
        };
        f.checked = Some(now);
        let Some(off) = off else { return Ok(()) };
        let place = clock.timeline(place.max(0.) as u64);
        let own = tempo::at(&clock.sections, place).bpm_at(place).f64();
        let faster = bpm / own - 1.;
        if faster.abs() > audio::STEER * 0.75 {
            if let Some(p) = &self.play {
                p.steer(0.);
            }
            f.off = None;
            if self.follow_tempo()? {
                // Playback may have gone on at the right place with it.
                if self.sync.meet.fading.is_empty() && what != Follow::Tempo {
                    return self.follow_locate(None);
                }
                return Ok(());
            }
            if !self.now.session.one_tempo() || what == Follow::Position {
                self.status = said!("External clock at {bpm:.2} BPM, the song at {own:.2} here", bpm, own);
            }
            return Ok(());
        }
        self.follow_steer(off, faster, theirs.is_some())
    }
    /// Make up for a distance by speed, or by going on elsewhere.
    fn follow_steer(&mut self, off: f64, faster: f64, moves: bool) -> Result<()> {
        let (Some(f), Some(p)) = (&mut self.sync.follower, &self.play) else {
            return Ok(());
        };
        // Only a while after a start it is known how well that went.
        let fresh = f.tries < 3;
        f.tries = (f.tries + 1).min(3);
        let smooth = f.off.map_or(off, |was| was + (off - was) * 0.2);
        f.off = moves.then_some(smooth);
        let jitter = f.jitter().unwrap_or(0.);
        let far = moves && (fresh && off.abs() > FRESH || smooth.abs() > FAR);
        if far && !self.live.running {
            if fresh && off.abs() > FRESH {
                f.tries = 0;
            }
            f.off = None;
            if !self.go_on(None)? {
                let by_code = self.sync.follower.as_ref().is_some_and(Follower::by_code);
                return match by_code {
                    true => self.follow_code_start(self.moment()),
                    false => self.follow_locate(None),
                };
            }
            return Ok(());
        }
        if smooth.abs() > FAR {
            self.status = said!("{smooth:+.0} ms from the external clock", smooth = smooth * 1000.);
        }
        let by = if moves { smooth } else { 0. };
        p.steer(faster - by / filter::catch(jitter));
        Ok(())
    }

    /// Stay with time code: start with it, wait for it, and stop without it.
    fn follow_code(&mut self, now: Instant) -> Result<()> {
        let playing = self.play.is_some();
        let Some(f) = &mut self.sync.follower else {
            return Ok(());
        };
        if f.holds && !playing {
            // Somebody has stopped it here, or the song is over.
            (f.holds, f.held) = (false, true);
        }
        f.holds = playing;
        let quiet = f.chase.silent(now);
        let on = f.chase.locked(now, BLINK);
        if on {
            f.known = Some(now);
        } else {
            // It may be gone for some frames, or be found at another place.
            let since = |t: Instant| now.saturating_duration_since(t).as_secs_f64();
            let lost = match quiet.is_finite() {
                true => quiet > f.dropout.max(BLINK) as f64 + 0.5,
                false => {
                    let frames = f.dropout.max(BLINK * 2) as f64;
                    f.known
                        .is_none_or(|t| since(t) * f.chase.rate.speed() > frames)
                }
            };
            if lost {
                let was = f.known.take().is_some();
                f.held = false;
                if was && playing && f.what != Follow::Tempo {
                    f.holds = false;
                    self.pause()?;
                    self.status = say("Stopped without time code").into();
                }
                self.follow_parked();
            }
            return Ok(());
        }
        if f.what == Follow::Tempo {
            if playing && self.follow_due(now) {
                let speed = self.follow_speed();
                self.follow_steer(0., speed, false)?;
            }
            return Ok(());
        }
        if !playing {
            return match self.sync.follower.as_ref().is_some_and(|f| f.held) {
                true => Ok(()),
                false => self.follow_code_start(now),
            };
        }
        if !self.follow_due(now) {
            return Ok(());
        }
        let Some(place) = self.sync.follower.as_ref().and_then(|f| f.place(now)) else {
            return Ok(());
        };
        let off = self.follow_apart(self.follow_round(place), now);
        let end = self.now.session.end() as f64;
        if place < -AHEAD * RATE as f64 || !self.looping && place >= end {
            // It has gone to where this song is not.
            if off.is_some() {
                self.pause()?;
                if let Some(f) = &mut self.sync.follower {
                    f.holds = false;
                }
                self.follow_park(place);
            }
            return Ok(());
        }
        let Some(off) = off else { return Ok(()) };
        if let Some(f) = &mut self.sync.follower {
            f.checked = Some(now);
        }
        let speed = self.follow_speed();
        self.follow_steer(off, speed, true)
    }
    /// How much faster than its own rate time code runs.
    fn follow_speed(&self) -> f64 {
        let f = self.sync.follower.as_ref();
        let speed = f.and_then(|f| f.chase.speed()).unwrap_or(1.);
        (speed - 1.).clamp(-audio::STEER, audio::STEER)
    }
    fn follow_parked(&mut self) {
        let Some(f) = self
            .sync
            .follower
            .as_mut()
            .filter(|f| f.what != Follow::Tempo)
        else {
            return;
        };
        let (Some(stamp), None) = (f.chase.parked, &self.play) else {
            return;
        };
        // It is looked at once, so that the playhead can be moved from there.
        if f.stood.replace(stamp) == Some(stamp) {
            return;
        }
        if let Some(frame) = stamp.frame(f.chase.rate) {
            let place = f.tape.place(frame as f64);
            self.follow_park(place);
        }
    }
    fn follow_code_start(&mut self, now: Instant) -> Result<()> {
        let ahead = self.follow_ready();
        let at = now + Duration::from_secs_f64(ahead);
        let Some(f) = &mut self.sync.follower else {
            return Ok(());
        };
        let Some(place) = f.place(at) else {
            return Ok(());
        };
        let speed = f.chase.speed().unwrap_or(1.).clamp(0.5, 2.);
        f.tries = 0;
        let (frame, at) = if place >= 0. {
            (self.follow_round(place), at)
        } else {
            // The song has not begun by then. It begins with its first frame.
            let wait = -place / RATE as f64 / speed;
            if wait > AHEAD {
                return Ok(());
            }
            (0., at + Duration::from_secs_f64(wait))
        };
        if frame >= self.now.session.end() as f64 || self.now.session.tracks.is_empty() {
            return Ok(());
        }
        self.follow_start(frame, at)?;
        let f = self.sync.follower.as_ref();
        let name = f.map_or("", |f| f.chase.rate.name());
        self.status = said!("Following time code at {name} frames a second", name);
        Ok(())
    }
}

/// Bounds of what may be missing, in frames.
pub(crate) const DROPOUTS: std::ops::RangeInclusive<u32> = 0..=120;
/// Which rate a message means can depend on what is set.
pub(crate) fn rate_step(now: Rate, d: i32) -> Rate {
    let at = Rate::ALL.iter().position(|r| *r == now).unwrap_or(0) as i32;
    Rate::ALL[(at + d.signum()).rem_euclid(Rate::ALL.len() as i32) as usize]
}

#[cfg(test)]
#[path = "follow_code_tests.rs"]
mod tests;
