// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording into the arrangement: which tracks, from where, over what time,
//! and what becomes of it.
//!
//! While it runs, everything that comes in is written down from before the
//! first moment that counts to after the last. Where the passes lie in that is
//! settled at the end, from two clocks and the delays that the devices tell. So
//! punch points and loop ends are exact, however the program was kept waiting.
//! Playback runs on a copy of the project, in which the time that is recorded
//! is empty on the recorded tracks and the song has no end.
use super::*;
use crate::session::key::Pull;
use crate::session::{LiveMidi, Note, Recorder, PPQ};
use audio::{
    automation::{Curve, Owner, Param, Point, Shape},
    performance::Clock,
    takes::{
        journal::{self, Journal},
        thru::{Thru, Voice as Heard},
        Depth, Keep, Lane, Line, Reel, Roll, Tap, Watch,
    },
};
use session::catalog::usual::Kind;
use session::{
    launcher::Lap,
    mixed::Kind as Holds,
    takes::{Input, Monitor, Pass as Shot, Take},
    Clip, Track,
};
use std::{collections::VecDeque, time::Duration};

#[path = "record/input.rs"]
mod input;
#[path = "record/page.rs"]
mod page;

/// How long after the end the last input may still arrive.
const TRAIL: Duration = Duration::from_millis(600);
/// What the bottom line says while it counts in, and from then on.
const COUNTING: &str = "Counting in   •   R or Space to finish";
fn going(punch: bool) -> &'static str {
    match punch {
        true => "Recording between the punch points   •   R or Space to finish",
        false => "Recording • R or Space to finish",
    }
}
/// Shortest pass that is kept beside others, in frames.
const LEAST: u64 = RATE as u64 / 20;
/// Notes this early still mean the first beat: a thirty-second note.
const EARLY: u32 = PPQ / 8;
/// Played notes that are remembered, and for how long.
const HEARD: usize = 32_768;
/// Messages, and moves of controls, that one recording keeps.
const KEPT: usize = 1 << 20;
const LONG: Duration = Duration::from_secs(600);
/// A rest this long ends a phrase.
const REST: Duration = Duration::from_secs(3);
pub(super) const GRIDS: [(u32, &str); 7] = [
    (0, "Off"),
    (480, "1/4"),
    (240, "1/8"),
    (160, "1/8 T"),
    (120, "1/16"),
    (80, "1/16 T"),
    (60, "1/32"),
];

/// How this user records. Kept with the settings of the program.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub depth: Depth,
    /// Samples that takes are moved earlier, on top of what devices tell.
    pub offset: i64,
    /// Bars played before the recording, and bars counted before those.
    pub pre_roll: u8,
    pub count_in: u8,
    /// Played notes take the place of what is there, instead of joining it.
    pub replace: bool,
    /// All rounds of a loop become one take of notes.
    pub merge: bool,
    /// Position in `GRIDS`.
    pub grid: u8,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            depth: Depth::Float,
            offset: 0,
            pre_roll: 0,
            count_in: 0,
            replace: false,
            merge: false,
            grid: 0,
        }
    }
}
impl Settings {
    pub const FAR: i64 = RATE as i64;
}

/// One track that is recorded.
#[derive(Clone, Debug)]
struct Target {
    /// None makes a new track.
    track: Option<usize>,
    name: String,
    /// None records notes.
    input: Option<Input>,
    /// Which recording it is in, and which file of that.
    reel: usize,
    file: usize,
}
/// A setting that was moved while notes were recorded.
struct Move {
    at: Instant,
    track: usize,
    param: Param,
    value: f32,
}
pub(super) struct Pass {
    targets: Vec<Target>,
    reels: Vec<Reel>,
    /// The first reel comes from a device. The others come from the mix.
    device: bool,
    watch: Watch,
    clock: Clock,
    /// Delay of the output when it was last heard of.
    output: f64,
    /// Performance frames where recording may begin and where it has ended.
    begin: u64,
    end: Option<(u64, Instant)>,
    lap: Option<Lap>,
    punch: Option<(u64, u64)>,
    events: Vec<(Instant, LiveMidi, usize, Option<Pull>)>,
    /// What plug-ins have sent, if a track records that.
    sent: Vec<audio::Sent>,
    moves: Vec<Move>,
    /// It was said that there is room for no more of them.
    full: bool,
    /// Playback was there before the recording and goes on after it.
    joined: bool,
    /// End of the song that playback goes by.
    song: u64,
    journal: Option<journal::Open>,
    noted: bool,
    /// Rounds of a loop whose notes can be heard already.
    rounds: usize,
    lost: u64,
}
/// A message that was played while nothing was recorded.
struct Played {
    at: Instant,
    message: LiveMidi,
    slot: usize,
    /// Which way notes were brought into the key, if they were.
    pull: Option<Pull>,
    /// Where the song was, on the timeline, if it was playing.
    frame: Option<f64>,
}
#[derive(Default)]
pub(super) struct Tape {
    line: Option<Line>,
    /// What the line was opened with.
    wired: Option<audio::AudioConfig>,
    thru: Option<Thru>,
    /// The state of the project that the monitor knows.
    seen: Option<(u64, u64)>,
    /// The monitor could not be opened for these tracks.
    refused: Option<Vec<usize>>,
    pub(super) pass: Option<Pass>,
    played: VecDeque<Played>,
    /// Takes that a program has left when it died.
    pub left: Vec<(PathBuf, Journal)>,
    /// Takes that are part of a project, by its key, and in none of its files
    /// yet.
    unsaved: Vec<(u64, journal::Open)>,
    /// The page with the settings is shown in place of the Takes page.
    pub page: bool,
    /// Stands in for the input device in tests: every line opened so far.
    #[cfg(test)]
    pub room: Option<(u32, usize, Vec<audio::simulated::Mouth>)>,
}
impl Tape {
    /// Hand over what belongs to the program when another project is shown.
    pub fn moved_on(&mut self) {
        (self.thru, self.line, self.seen, self.refused) = (None, None, None, None);
        self.played.clear();
    }
    pub fn line_mut(&mut self) -> Result<&mut Line> {
        self.line.as_mut().context("The input is not open")
    }
    pub fn line_ref(&self) -> Option<&Line> {
        self.line.as_ref()
    }
    pub fn is_open(&self) -> bool {
        self.line.is_some()
    }
    /// The rate that the input runs at.
    pub fn rate(&self) -> Option<u32> {
        self.line.as_ref().map(|l| l.rate)
    }
}

/// The parts of a performance that are recorded, as performance frame, timeline
/// frame and length. A loop makes one for each round.
fn stretches(
    begin: u64,
    end: u64,
    lap: Option<Lap>,
    punch: Option<(u64, u64)>,
) -> Vec<(u64, u64, u64)> {
    let (a, b) = punch.unwrap_or((0, u64::MAX));
    let mut out = vec![];
    let mut at = begin;
    while at < end {
        let (here, until) = match lap {
            Some(lap) => (lap.timeline(at), lap.wrap(at)),
            None => (at, u64::MAX),
        };
        let len = until.min(end) - at;
        let (from, to) = (here.max(a), (here + len).min(b));
        if from < to {
            out.push((at + from - here, from, to - from));
        }
        at += len;
    }
    if out.len() > 1 {
        // A round that was hardly begun was not meant.
        out.retain(|s| s.2 >= LEAST);
    }
    out
}
/// Notes struck between two performance frames, in ticks from the first one.
/// Messages come with their frames. `held` keeps those that were down already
/// when it began.
pub(super) fn struck(
    events: impl Iterator<Item = (f64, LiveMidi)>,
    (start, end): (u64, u64),
    count: &tempo::Counter,
    bend: f32,
    held: bool,
) -> Result<Vec<Note>> {
    // Everything counts from well before the start.
    let lead = EARLY + session::BAR * 8;
    let last = count.ticks((end - start) as f64).round() as u32 + lead;
    let mut recorder = Recorder::bending(bend);
    for (at, message) in events {
        let ticks = count.ticks(at - start as f64).round() + lead as f64;
        recorder.event(ticks.max(0.) as u32, message)?;
    }
    let from = if held { 0 } else { lead - EARLY };
    let played = recorder.finish(last).into_iter().map(|n| n.1);
    let mut out: Vec<Note> = played
        .filter(|n| n.tick >= from && n.tick < last && n.tick + n.len > lead)
        .map(|n| {
            let tick = n.tick.max(lead);
            let len = (n.tick + n.len).min(last) - tick;
            Note {
                tick: tick - lead,
                len: len.max(1),
                ..n
            }
        })
        .collect();
    out.sort_unstable();
    out.dedup_by(|b, a| (a.tick, a.key) == (b.tick, b.key));
    Ok(out)
}
fn bars(s: &Session, at: u64, n: u8) -> u64 {
    // The count goes at the tempo that is about to be played.
    let x = s.section(at);
    (n as f64 * x.measure() * x.bpm_at(at).beat()).round() as u64
}
pub(in crate::studio) fn input_picks(input: Input, channels: usize) -> Vec<usize> {
    match input {
        Input::Mono(n) => vec![n as usize],
        // A microphone with one channel is heard on both sides.
        Input::Pair(0) if channels == 1 => vec![0],
        Input::Pair(n) => vec![n as usize, n as usize + 1],
        _ => vec![],
    }
}

impl Studio {
    pub fn recording(&self) -> bool {
        self.tape.pass.is_some()
    }
    pub(super) fn recorder(&self) -> &Settings {
        &self.shelf.settings.record
    }
    pub(super) fn recorder_set(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.shelf.settings.record);
        self.keep_settings();
    }
    pub(super) fn keep(&self) -> Result<Keep> {
        Ok(Keep {
            dir: self.place("Takes")?,
            depth: self.recorder().depth,
            scratch: None,
        })
    }
    // ------------------------------------------------------------ recording

    /// Arm the selected tracks, or stop recording onto them.
    pub(super) fn arm_chosen(&mut self) -> Result<()> {
        let (tracks, _) = self.chosen();
        let all = tracks.iter().all(|i| self.live.armed(*i));
        for i in tracks {
            if self.live.armed(i) == all {
                self.arm(i)?;
            }
        }
        Ok(())
    }
    pub(super) fn armed_tracks(&self) -> Vec<usize> {
        let count = self.now.session.tracks.len();
        (0..count).filter(|i| self.live.armed(*i)).collect()
    }
    /// Start to record, or finish what is being recorded.
    pub(super) fn toggle_record(&mut self) -> Result<()> {
        if self.recording() {
            return self.tape_end();
        }
        let armed = self.armed_tracks();
        let target = |track, name: String, input| Target {
            track,
            name,
            input,
            reel: 0,
            file: 0,
        };
        let mut targets = vec![];
        let (any, mut left) = (!armed.is_empty(), vec![]);
        for i in armed {
            let t = &self.now.session.tracks[i];
            // Armed for both, it is recorded twice at the same time.
            for kind in Holds::ALL.into_iter().filter(|k| t.lane.records(*k)) {
                let input = (kind == Holds::Audio).then_some(t.lane.record.input);
                if input == Some(Input::None) {
                    left.push(t.lane.name.clone());
                    continue;
                }
                targets.push(target(Some(i), t.lane.name.clone(), input));
            }
        }
        // Those whose input this device does not have wait for another one.
        let there = |t: &Target| t.input.is_none_or(|i| self.input_there(i));
        if targets.iter().any(there) {
            let gone = targets.iter().filter(|t| !there(t));
            left.extend(gone.map(|t| t.name.clone()));
            targets.retain(there);
        }
        ensure!(
            !any || !targets.is_empty(),
            "Choose an input for {left} first",
            left = left.join(", ")
        );
        if targets.is_empty() {
            // Nobody is armed: new tracks, as many as the page says.
            match self.panel.io.channels {
                0 => targets.push(target(None, say("Recorded take").into(), Some(Input::default()))),
                n => targets.extend(
                    (0..n as u8)
                        .map(|k| target(None, told!("Input {number}", number = k + 1), Some(Input::Mono(k)))),
                ),
            }
        }
        self.tape_begin(targets)?;
        if !left.is_empty() {
            self.status += &told!("   •   Without an input: {left}", left = left.join(", "));
        }
        Ok(())
    }
    /// Start or finish recording notes only: onto the armed tracks that take
    /// some, else onto the selected one, else onto a new track.
    pub(super) fn notes_record(&mut self) -> Result<()> {
        if self.recording() {
            return self.tape_end();
        }
        if self.midi_recording() {
            return self.midi_finish();
        }
        ensure!(!self.live.running, "Stop the performance first");
        let notes = |i: &usize| {
            let t = self.now.session.tracks.get(*i);
            t.is_some_and(|t| t.lane.records(Holds::Notes))
        };
        let mut on: Vec<usize> = self.armed_tracks().into_iter().filter(notes).collect();
        if on.is_empty() {
            on.extend(Some(self.now.track).filter(notes));
        }
        if on.is_empty() {
            self.release()?;
            self.finish_write();
            return self.midi_record();
        }
        let target = |i: usize| Target {
            track: Some(i),
            name: self.now.session.tracks[i].lane.name.clone(),
            input: None,
            reel: 0,
            file: 0,
        };
        let targets = on.into_iter().map(target).collect();
        self.tape_begin(targets)
    }
    /// Record one input onto a new track.
    pub(super) fn record_new(&mut self, name: String, input: Input) -> Result<()> {
        self.tape_begin(vec![Target {
            track: None,
            name,
            input: Some(input),
            reel: 0,
            file: 0,
        }])
    }
    fn tape_begin(&mut self, mut targets: Vec<Target>) -> Result<()> {
        ensure!(!self.filing(), "Finish file work before recording");
        ensure!(
            !self.live.running && self.live.take.is_none(),
            "Stop the performance before recording into the arrangement"
        );
        let mut tracks = targets.iter().filter_map(|t| t.track);
        tracks.try_for_each(|i| self.recordable(i))?;
        let more = targets.iter().filter(|t| t.track.is_none()).count();
        ensure!(
            self.now.session.tracks.len() + more <= session::MAX_TRACKS,
            "Free a track before recording"
        );
        let punch = self.panel.punch_in.zip(self.panel.punch_out);
        ensure!(
            self.panel.punch_in.is_some() == self.panel.punch_out.is_some()
                && punch.is_none_or(|(a, b)| a < b && self.cursor < b),
            "Set both punch points in order and start before Out"
        );
        ensure!(self.cursor < MAX_FRAMES, "At timeline limit");
        self.release()?;
        self.finish_write();
        if self.hosted_capturing() {
            // Both would take away what the other waits for.
            self.capture_notes()?;
        }
        self.lanes_alone(None)?;
        let mut without = "";
        let ported = |t: &Target| {
            let from = t.track.and_then(|i| self.notes_from(i));
            t.input.is_none() && from.is_none()
        };
        if targets.iter().any(ported) {
            if let Err(e) = self.notes_ready() {
                // Tracks of audio do not have to wait for a keyboard.
                let rest = targets.into_iter().filter(|t| {
                    let from = t.track.and_then(|i| self.notes_from(i));
                    t.input.is_some() || from.is_some()
                });
                targets = rest.collect();
                ensure!(!targets.is_empty(), e);
                without = "   •   No notes, as there is no MIDI input";
            }
            self.control_messages();
            self.control.ports.overflowed();
        }
        if self.play.as_ref().is_some_and(Playback::done) {
            self.pause()?;
        }
        let joined = self.play.is_some();
        // Loops are recorded in rounds, if one was marked. The whole song
        // repeats by default, and that is not what a new part should end with.
        let lap = self.arrange.cycle.filter(|_| self.looping);
        let lap = match joined {
            true => self.play.as_ref().and_then(Playback::lap),
            false => lap.map(|(from, to)| Lap { from, to }),
        };
        let lap = lap.filter(|l| joined || self.cursor < l.to);
        let punch = punch.or(lap.map(|l| (l.from, l.to)).filter(|_| !joined));
        let set = *self.recorder();
        let s = &self.now.session;
        // Recording begins at the punch point or the playhead, and playback
        // some bars before that.
        let first = punch.map_or(self.cursor, |p| p.0.max(self.cursor));
        let start = match (joined, set.pre_roll) {
            (true, _) => self.play.as_ref().map_or(0, Playback::performed),
            (_, 0) => self.cursor,
            (_, n) => first.saturating_sub(bars(s, first.max(1) - 1, n)),
        };
        let begin = if joined { start } else { first };
        let intro = match joined {
            true => 0,
            false => bars(s, start, set.count_in),
        };
        let from = punch.map_or(begin, |p| p.0.max(begin));
        let song = match joined {
            true => s.end(),
            false => MAX_FRAMES,
        };
        let view = self.tape_view(&targets, (from, punch.map(|p| p.1)), lap, song)?;
        let sends = targets.iter().filter(|t| t.input.is_none());
        let mut sends = sends.filter_map(|t| t.track);
        let notes = sends.any(|i| self.notes_from(i).is_some());
        // Inputs are open before the first frame is played.
        let keep = self.keep()?;
        let (mut reels, mut taps) = (vec![], vec![]);
        let inputs = targets.iter().filter_map(|t| t.input);
        let channels = inputs.map(Input::channels).max().unwrap_or(0);
        let device = channels > 0;
        let opened = (|| -> Result<()> {
            if device {
                self.line_ready(channels)?;
                let line = self.tape.line.as_mut().context("No input")?;
                let mut lanes = vec![];
                let outside = |t: &&mut Target| t.input.is_some_and(|i| !i.inside());
                for t in targets.iter_mut().filter(outside) {
                    t.file = lanes.len();
                    lanes.push(Lane {
                        name: t.name.clone(),
                        picks: input_picks(t.input.unwrap_or_default(), line.channels),
                    });
                }
                reels.push(line.record(&keep, &lanes, self.now.session.chosen)?);
            }
            let inside = |t: &&mut Target| t.input.is_some_and(Input::inside);
            for t in targets.iter_mut().filter(inside) {
                t.reel = reels.len();
                let input = t.input.unwrap_or_default();
                let (tap, reel) = Tap::new(&view, input, &keep, &t.name)?;
                taps.push(tap);
                reels.push(reel);
            }
            if joined {
                let p = self.play.as_ref().context("Start the transport first")?;
                p.replace_graph(&view, p.lap().is_some())?;
                p.record_from(taps);
                p.sent();
                p.note_down(notes);
            } else {
                let roll = Roll {
                    intro,
                    taps,
                    notes,
                    ..Roll::default()
                };
                self.cursor = start;
                self.play = Some(self.tape_output(&view, start, lap.is_some(), roll)?);
                self.midi.roll.follow = true;
                self.sync.play(self.play.as_ref().unwrap().clock());
                self.control_play();
                self.live.base = Some(self.now.session.clone());
            }
            Ok(())
        })();
        if let Err(e) = opened {
            if let Some(line) = &mut self.tape.line {
                line.finish();
            }
            for f in reels.iter_mut().flat_map(|r| {
                let _ = r.stop();
                &r.files
            }) {
                let _ = std::fs::remove_file(&f.original);
            }
            return Err(e);
        }
        let p = self.play.as_ref().context("Start the transport first")?;
        let entry = |t: &Target| {
            let reel = reels.get(t.reel)?;
            Some(journal::Entry {
                name: t.name.clone(),
                file: reel.files.get(t.file)?.original.clone(),
                place: start as i64,
            })
        };
        let lanes: Vec<_> = targets
            .iter()
            .filter(|t| t.input.is_some())
            .filter_map(entry)
            .collect();
        let note = Journal {
            title: self.title.clone(),
            file: self.file.clone(),
            lanes,
            start: begin,
            lap: lap.map(|l| (l.from, l.to)),
            punch,
            ..Journal::default()
        };
        let journal = match note.lanes.is_empty() {
            true => None,
            false => Some(journal::Open::new(&keep.dir, note)?),
        };
        self.tape.pass = Some(Pass {
            targets,
            reels,
            device,
            watch: Watch::default(),
            clock: p.clock(),
            output: p.latency(),
            begin,
            end: None,
            lap,
            punch,
            events: vec![],
            sent: vec![],
            moves: vec![],
            full: false,
            joined,
            song,
            journal,
            noted: false,
            rounds: 0,
            lost: 0,
        });
        self.status = say(match (intro > 0, punch) {
            (true, _) => COUNTING,
            (_, punch) => going(punch.is_some()),
        })
        .into();
        self.status += say(without);
        Ok(())
    }
    fn tape_output(&mut self, s: &Session, at: u64, cycle: bool, roll: Roll) -> Result<Playback> {
        let mix = self.master_open()?;
        let roll = Roll {
            mix,
            click: self.control.click,
            beat: self.phones.beat,
            style: self.phones.style,
            ..roll
        };
        let play = self.tape_rolling(s, at, cycle, roll);
        if play.is_err() {
            self.master_undo();
        }
        play
    }
    fn tape_rolling(
        &mut self,
        s: &Session,
        at: u64,
        cycle: bool,
        mut roll: Roll,
    ) -> Result<Playback> {
        roll.begin = self.meet_start(roll.intro, true);
        self.hand_roll(&mut roll);
        let roll = match self.hand_begin(s, (at, cycle), None, roll)? {
            Ok(play) => return Ok(play),
            Err(roll) => roll,
        };
        #[cfg(test)]
        if let Some(desk) = &mut self.live.desk {
            let (play, out) = Playback::simulated_roll(s, at, cycle, RATE, None, roll)?;
            desk.push(out);
            return Ok(play);
        }
        Playback::on(&self.rig(), s, at, cycle, None, roll).context("Overdub output unavailable")
    }
    /// The project as it plays during a recording: without what is replaced,
    /// and open at the end.
    fn tape_view(
        &self,
        targets: &[Target],
        (from, to): (u64, Option<u64>),
        lap: Option<Lap>,
        song: u64,
    ) -> Result<Session> {
        let mut s = self.now.session.clone();
        let quiet = |t: &&Target| t.input.is_some() || self.recorder().replace;
        let to = to.unwrap_or(MAX_FRAMES);
        for t in targets.iter().filter(quiet).filter(|_| from < to) {
            // What it has of the other kind goes on beside the recording.
            let kind = if t.input.is_some() { Holds::Audio } else { Holds::Notes };
            if let Some(i) = t.track {
                s.clear_kind(i, kind, (from, to))?;
            }
        }
        if s.tracks.is_empty() {
            let mut t = session::import_rest()?;
            t.lane.mute = true;
            s.tracks.push(t);
        }
        // Holds the song open up to its end, or as far as there can be one.
        s.tracks[0].lane.clips.push(Clip {
            start: song - 1,
            ..Clip::blank()
        });
        s.cycle = lap.map(|l| (l.from, l.to));
        Ok(s)
    }
    /// Another state of the project while it is being recorded.
    pub(super) fn tape_rebuild(&mut self) -> Result<()> {
        let view = self.pass_view(&[])?;
        if let Some(p) = &self.play {
            p.replace_graph(&view, p.lap().is_some())?;
        }
        self.hold_on();
        Ok(())
    }
    /// The project as the recording that runs plays it.
    pub(super) fn tape_heard(&self) -> Result<Session> {
        self.pass_view(&[])
    }
    fn pass_view(&self, notes: &[(usize, Vec<Shot>)]) -> Result<Session> {
        let pass = self.tape.pass.as_ref().context("Nothing is recorded")?;
        let from = pass
            .punch
            .map_or(pass.begin, |p| p.0.max(pass.begin.min(p.1 - 1)));
        let to = pass.punch.map(|p| p.1);
        let mut s = self.tape_view(&pass.targets, (from, to), pass.lap, pass.song)?;
        for (i, shots) in notes {
            s.lay_passes(*i, shots)?;
        }
        if !notes.is_empty() && s.end() != pass.song {
            // The stand-in went with the first real clip.
            s.tracks[0].lane.clips.push(Clip {
                start: pass.song - 1,
                ..Clip::blank()
            });
        }
        Ok(s)
    }

    /// Follow a running recording, and the monitor whether or not one runs.
    pub(super) fn tape_tick(&mut self) -> Result<()> {
        self.arrange.lanes_of.taping = self.tape_shown();
        if let Some(line) = &self.tape.line {
            let peaks: Vec<f32> = (0..line.channels).map(|c| line.peak(c)).collect();
            let shown = self.metered(line.channels);
            let top = shown.iter().filter_map(|c| peaks.get(*c));
            self.panel.peak = top.fold(self.panel.peak * 0.8, |a, b| a.max(*b));
            self.wires_heard(&peaks);
        }
        self.monitor_tick();
        if self.tape.line.is_none() {
            // Nothing listens, so there is no level to show.
            self.panel.peak = 0.;
        }
        let now = self.moment();
        let Some(pass) = &mut self.tape.pass else {
            return Ok(());
        };
        if let Some(p) = &self.play {
            pass.output = p.latency();
            if pass.end.is_none() {
                pass.sent.extend(p.sent());
            }
            if let Some(line) = self.tape.line.as_ref().filter(|_| pass.device) {
                pass.watch.look(&pass.clock, line, now);
                pass.watch.lag(line, pass.output);
            }
        }
        let lost: u64 = pass.reels.iter().map(|r| r.lost().0).sum();
        if lost > pass.lost {
            pass.lost = lost;
            let times: u64 = pass.reels.iter().map(|r| r.lost().1).sum();
            self.status = said!(
                "{what} in the recording, {lost} frames in all   •   Silence stands in their place",
                what = arrange::count(times as usize, "gap"),
                lost
            );
        }
        if !pass.noted {
            self.tape_note()?;
        }
        let Some(pass) = &self.tape.pass else {
            return Ok(());
        };
        if let Some((end, since)) = pass.end {
            let late = now.saturating_duration_since(since) > TRAIL;
            if late || self.tape_whole(end) {
                return self.tape_keep(end);
            }
            return Ok(());
        }
        let broken = pass.device && self.tape.line.as_ref().is_none_or(Line::failed);
        let stuck = pass.reels.iter().any(|r| r.failed() || r.full());
        let over = self
            .play
            .as_ref()
            .is_none_or(|p| p.done() || p.performed() >= MAX_FRAMES - RATE as u64);
        if broken || stuck || over {
            let done = self.tape_end();
            if broken {
                // So the output may be gone as well, which is no other trouble.
                self.status = say("The input was lost. What came until then is kept").into();
                return Ok(());
            }
            return done;
        }
        if self.status.starts_with(say(COUNTING)) && self.play.as_ref().is_some_and(|p| p.counting() == 0) {
            let now = going(pass.punch.is_some());
            self.status = self.status.replacen(say(COUNTING), say(now), 1).into();
        }
        self.tape_rounds()
    }
    /// What the arrangement shows of a running recording.
    fn tape_shown(&self) -> Option<(Vec<usize>, u64, u64)> {
        let pass = self.tape.pass.as_ref()?;
        let p = self.play.as_ref()?;
        let tracks = pass.targets.iter().filter_map(|t| t.track).collect();
        let now = p.position();
        let from = pass.punch.map_or(pass.begin, |x| x.0.max(pass.begin));
        // Rounds of a loop begin with it.
        let from = match pass.lap {
            Some(lap) if now < from => lap.from,
            _ => from,
        };
        let to = pass.punch.map_or(now, |x| now.min(x.1));
        (from < to && p.counting() == 0).then_some((tracks, from, to))
    }
    /// Tell the journal where the files belong, once that is known.
    fn tape_note(&mut self) -> Result<()> {
        let places: Vec<Option<i64>> = {
            let Some(pass) = &self.tape.pass else {
                return Ok(());
            };
            (0..pass.reels.len()).map(|k| self.tape_place(k)).collect()
        };
        let Some(pass) = &mut self.tape.pass else {
            return Ok(());
        };
        if places.iter().any(Option::is_none) {
            return Ok(());
        }
        pass.noted = true;
        if let Some(j) = &mut pass.journal {
            let heard = pass.targets.iter().filter(|t| t.input.is_some());
            for (e, t) in j.now.lanes.iter_mut().zip(heard) {
                e.place = places[t.reel].unwrap_or(e.place);
            }
            j.write()?;
        }
        Ok(())
    }
    /// The performance frame that the first frame of a recording belongs to.
    fn tape_place(&self, reel: usize) -> Option<i64> {
        let pass = self.tape.pass.as_ref()?;
        let began = pass.reels.get(reel)?.began()?;
        if reel > 0 || !pass.device {
            return Some(began as i64);
        }
        let offset = self.recorder().offset;
        let line = self.tape.line.as_ref()?;
        pass.watch.place(line, pass.output, offset, began)
    }
    /// Whether everything up to a performance frame has come in.
    fn tape_whole(&self, end: u64) -> bool {
        let Some(pass) = &self.tape.pass else {
            return true;
        };
        if end <= pass.begin {
            // It ended in the count-in.
            return true;
        }
        (0..pass.reels.len()).all(|k| {
            let place = self.tape_place(k);
            place.is_some_and(|p| p + pass.reels[k].received() as i64 >= end as i64)
        })
    }
    /// The end was asked for. The last sounds are still on their way.
    pub(super) fn tape_end(&mut self) -> Result<()> {
        let now = self.moment();
        // Keys that were played before this.
        self.tape_hear();
        let Some(pass) = &mut self.tape.pass else {
            return Ok(());
        };
        if pass.end.is_some() {
            return Ok(());
        }
        let end = self.play.as_ref().map_or(pass.begin, Playback::performed);
        if let Some(p) = &self.play {
            // The mix is ahead of what is heard, so all of it is there.
            pass.sent.extend(p.sent());
        }
        pass.end = Some((end, now));
        let joined = pass.joined;
        let live = self.play.as_ref().is_some_and(|p| !p.done());
        if !(joined && live) {
            self.pause()?;
        }
        self.status = say("Finishing the take").into();
        if self.tape_whole(end) {
            return self.tape_keep(end);
        }
        Ok(())
    }
    /// Take in what was played on MIDI ports since the last look.
    fn tape_hear(&mut self) {
        let notes = |p: &Pass| p.targets.iter().any(|t| t.input.is_none());
        if self.tape.pass.as_ref().is_some_and(notes) {
            for (at, message, slot, _) in self.control_messages() {
                self.tape_midi(at, message, slot);
            }
        }
    }
    /// One message while a recording may be running, or not.
    pub(super) fn tape_midi(&mut self, at: Instant, message: LiveMidi, slot: usize) {
        let pull = self.midi.roll.tools.correct;
        if let Some(pass) = &mut self.tape.pass {
            if pass.end.is_none() {
                match pass.events.len() < KEPT {
                    true => pass.events.push((at, message, slot, pull)),
                    false => self.tape_full(),
                }
            }
            return;
        }
        let clock = self.play.as_ref().map(Playback::clock);
        let late = self.play.as_ref().map_or(0., Playback::latency);
        let frame = clock.and_then(|c| {
            let f = c.count_at(at)? - late;
            Some(c.timeline(f.max(0.) as u64) as f64 + f.fract().max(0.))
        });
        let played = &mut self.tape.played;
        while played.len() >= HEARD
            || played
                .front()
                .is_some_and(|p| at.saturating_duration_since(p.at) > LONG)
        {
            played.pop_front();
        }
        played.push_back(Played {
            at,
            message,
            slot,
            pull,
            frame,
        });
    }
    /// A control has moved a setting of a track whose notes are recorded. It is
    /// heard, and written down in place of being changed for good.
    pub(super) fn tape_move(&mut self, owner: Owner, param: &Param, value: f32) -> bool {
        let now = self.moment();
        let (Some(pass), Owner::Track(i)) = (&mut self.tape.pass, owner) else {
            return false;
        };
        let mine = |t: &Target| t.track == Some(i) && t.input.is_none();
        if !pass.targets.iter().any(mine) {
            return false;
        }
        if pass.moves.len() >= KEPT {
            self.tape_full();
            return false;
        }
        pass.moves.push(Move {
            at: now,
            track: i,
            param: param.clone(),
            value,
        });
        if let Some(p) = &self.play {
            p.touch(owner, param, Some(value));
        }
        true
    }
    /// Said once, as what is played is heard all the same.
    fn tape_full(&mut self) {
        let pass = self.tape.pass.as_mut();
        if pass.is_some_and(|p| !std::mem::replace(&mut p.full, true)) {
            self.status = said!(
                "This recording has {KEPT} notes or moves of controls and keeps no more • R or Space to finish",
                KEPT);
        }
    }
    /// The tempo that notes of a track are kept at, also if it has none yet, and
    /// how far a wheel bends them.
    pub(super) fn keys_like(&self, t: &Track) -> (session::Bpm, f32) {
        match t.sequence() {
            Ok(seq) => {
                let bend = seq.patch.as_ref().and_then(|p| p.bend_range());
                (seq.bpm, bend.unwrap_or(2.))
            }
            Err(_) => (self.now.session.pace(), 2.),
        }
    }
    /// The notes of a track, as passes over the timeline.
    fn note_shots(&self, i: usize, end: u64) -> Result<Vec<Shot>> {
        let pass = self.tape.pass.as_ref().context("Nothing is recorded")?;
        let t = self.now.session.tracks.get(i).context("Track removed")?;
        let (bpm, bend) = self.keys_like(t);
        let set = self.recorder();
        let frame = |at: Instant| {
            let f = pass.clock.count_at(at).unwrap_or(pass.begin as f64);
            f - pass.output
        };
        let mine: Vec<(f64, LiveMidi)> = match self.notes_from(i) {
            // A plug-in tells the very frame.
            Some(from) => self.sent_notes(i, from, &pass.sent),
            None => {
                let own = pass.events.iter();
                let own = own.filter(|e| self.hears(i, e.2, e.1));
                let own = own.map(|e| (frame(e.0), e.1, e.3));
                self.corrected(i, own, |f| pass.clock.timeline(f.round().max(0.) as u64))
            }
        };
        let lines = |from: u64, len: u64| -> Vec<Curve> {
            let mut out: Vec<Curve> = vec![];
            let controls = mine.iter().filter_map(|(at, m)| match m {
                LiveMidi::Control { control, value, .. } if *control < 120 && *control != 64 => {
                    let v = value.min(&127);
                    Some((*at, Param::Control(*control), *v as f32 / 127.))
                }
                _ => None,
            });
            let moves = pass.moves.iter().filter(|m| m.track == i);
            let moves = moves.map(|m| (frame(m.at), m.param.clone(), m.value));
            for (at, param, v) in controls.chain(moves) {
                let at = at - from as f64;
                if at < 0. || at >= len as f64 {
                    continue;
                }
                let at = at as u64;
                let k = out
                    .iter()
                    .position(|c| c.param == param)
                    .unwrap_or_else(|| {
                        out.push(Curve {
                            param,
                            label: String::new(),
                            points: vec![],
                        });
                        out.len() - 1
                    });
                let points = &mut out[k].points;
                if points.last().is_none_or(|p: &Point| p.at < at) {
                    points.push(Point::new(at, v, Shape::Hold));
                } else if let Some(p) = points.last_mut() {
                    p.value = v;
                }
            }
            out
        };
        let mut out: Vec<Shot> = vec![];
        for (from, start, len) in stretches(pass.begin, end, pass.lap, pass.punch) {
            let events = mine.iter().copied();
            let notes = struck(
                events,
                (from, from + len),
                &self.now.session.counter(bpm, start),
                bend,
                false,
            )?;
            let mut take = Take {
                notes,
                lines: lines(from, len),
                ..Take::default()
            };
            self.unswing(&mut take.notes, t, start)?;
            if set.merge && pass.lap.is_some() {
                if let Some(first) = out.first_mut() {
                    merge(first, start, len, take, |a, b| {
                        let count = self.now.session.counter(bpm, a);
                        count.ticks((b - a) as f64).round() as u32
                    });
                    continue;
                }
            }
            out.push(Shot {
                start,
                len,
                take,
                over: !set.replace,
            });
        }
        out.retain(|s| !s.take.notes.is_empty() || !s.take.lines.is_empty());
        Ok(out)
    }
    /// Rounds of a loop that are merged are heard from the next round on.
    fn tape_rounds(&mut self) -> Result<()> {
        let Some((pass, p)) = self.tape.pass.as_ref().zip(self.play.as_ref()) else {
            return Ok(());
        };
        let Some(lap) = pass.lap.filter(|_| self.recorder().merge) else {
            return Ok(());
        };
        let now = p.performed();
        let done = now.saturating_sub(lap.from) / lap.len();
        // The very last keys of a round may come a moment after it.
        let early = now < lap.from + done * lap.len() + RATE as u64 / 20;
        if done as usize <= pass.rounds || early {
            return Ok(());
        }
        let end = lap.from + done * lap.len();
        let tracks = pass.targets.iter().filter(|t| t.input.is_none());
        let mut all = vec![];
        for i in tracks.filter_map(|t| t.track) {
            all.push((i, self.note_shots(i, end)?));
        }
        let view = self.pass_view(&all)?;
        if let Some(p) = &self.play {
            p.replace_graph(&view, true)?;
        }
        self.hold_on();
        if let Some(pass) = &mut self.tape.pass {
            pass.rounds = done as usize;
        }
        Ok(())
    }

    /// Everything is there: put it into the project.
    fn tape_keep(&mut self, end: u64) -> Result<()> {
        let places: Vec<Option<i64>> = {
            let count = self.tape.pass.as_ref().map_or(0, |p| p.reels.len());
            (0..count).map(|k| self.tape_place(k)).collect()
        };
        let mut shots: Vec<(usize, Vec<Shot>)> = vec![];
        let notes: Vec<(usize, usize)> = {
            let Some(pass) = &self.tape.pass else {
                return Ok(());
            };
            let all = pass.targets.iter().enumerate();
            let notes = all.filter(|(_, t)| t.input.is_none());
            notes.filter_map(|(k, t)| Some((k, t.track?))).collect()
        };
        for (k, i) in notes {
            shots.push((k, self.note_shots(i, end)?));
        }
        if let Some(line) = self.tape.line.as_mut() {
            line.finish();
        }
        let live = self.play.as_ref().filter(|p| !p.done());
        if let Some(p) = live {
            p.note_down(false);
            p.record_from(vec![]);
        }
        let Some(mut pass) = self.tape.pass.take() else {
            return Ok(());
        };
        let mut trouble = Ok(());
        for r in &mut pass.reels {
            trouble = trouble.and(r.stop());
        }
        let done = self.tape_place_all(&mut pass, end, places, shots);
        // The project has them, but only until it closes. The note about them
        // stays until one of its files has them, too.
        let kept = done.and_then(|()| {
            if let Some(j) = pass.journal.take() {
                self.takes_unsaved(j);
            }
            self.rebuild()
        });
        let path = pass.reels.first().and_then(|r| r.files.first());
        let path = path.map(|f| f.original.display().to_string());
        kept.and(trouble).with_context(|| match path {
            Some(p) => told!("Check the take at {p}", p),
            None => say("The notes were not kept").into(),
        })
    }
    fn tape_place_all(
        &mut self,
        pass: &mut Pass,
        end: u64,
        places: Vec<Option<i64>>,
        shots: Vec<(usize, Vec<Shot>)>,
    ) -> Result<()> {
        let mut next = self.now.clone();
        next.session.use_phrases_everywhere()?;
        let s = &mut next.session;
        let (mut takes, mut clips, mut names) = (0, vec![], vec![]);
        // Clips of notes, which are laid last so that they stay where they are.
        let (mut raw, mut keys) = (vec![], vec![]);
        let like = self.usual_piece(Kind::Audio).ok().flatten();
        let all = || pass.targets.iter().enumerate();
        let audio = all().filter(|t| t.1.input.is_some());
        for (k, target) in audio.chain(all().filter(|t| t.1.input.is_none())) {
            if target.input.is_none() {
                let Some(i) = target.track else { continue };
                let mine = shots.iter().find(|s| s.0 == k).map(|s| &s.1[..]);
                let mine = mine.unwrap_or(&[]);
                if mine.is_empty() {
                    continue;
                }
                controls(&mut s.tracks[i], mine);
                let hit = s.lay_passes(i, mine)?;
                raw.push(i);
                keys.extend(hit.into_iter().map(|j| (i, j)));
                takes += mine.len();
                if !names.contains(&target.name) {
                    names.push(target.name.clone());
                }
                continue;
            }
            if end <= pass.begin {
                // It ended in the count-in, perhaps before anything came in.
                continue;
            }
            let reel = &pass.reels[target.reel];
            let file = &reel.files[target.file];
            let place = places[target.reel].context("Nothing came from the input")?;
            // The file may begin a moment after the recording did.
            let begin = pass.begin.max(place.max(0) as u64);
            let parts = stretches(begin, end, pass.lap, pass.punch);
            if parts.is_empty() {
                continue;
            }
            let name = file.original.file_name().unwrap_or_default();
            let lay = |s: &mut Session, i: usize| -> Result<Vec<usize>> {
                let mut list = vec![];
                for &(from, start, len) in &parts {
                    let at = s.tracks[i].append_tape(&file.tape, from as i64 - place, len)?;
                    list.push(Shot {
                        start,
                        len,
                        take: Take {
                            from: Some(at),
                            file: name.to_string_lossy().into_owned(),
                            rate: reel.rate,
                            ..Take::default()
                        },
                        over: false,
                    });
                }
                s.lay_passes(i, &list)
            };
            let long: u64 = parts.iter().map(|p| p.2).sum();
            let room = |i: &usize| {
                let used = s.tracks[*i].media_for(session::mixed::Kind::Audio);
                let used = used.frames;
                used + long * 2 <= session::MAX_MEDIA
            };
            let i = match target.track.filter(room) {
                Some(i) => i,
                None => {
                    // A new track, or one more where no more audio fits.
                    ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
                    match &like {
                        Some(like) => _ = Self::usual_into(s, Kind::Audio, like)?,
                        None => s.tracks.push(session::import_rest()?),
                    }
                    let i = s.tracks.len() - 1;
                    let l = &mut s.tracks[i].lane;
                    l.name = target.name.clone();
                    l.record.input = target.input.unwrap_or_default();
                    i
                }
            };
            let hit = lay(s, i)?;
            clips.extend(hit.into_iter().map(|j| (i, j)));
            takes += parts.len();
            names.push(target.name.clone());
        }
        if takes == 0 {
            self.status = say("Nothing was recorded in this time").into();
            return Ok(());
        }
        if self.names_clips() {
            clips::patterns::name_fresh(s, &self.now.session, &clips);
        }
        s.check_whole()?;
        let whole = self.span >= self.now.session.end();
        if let Some(&(i, j)) = keys.first().or(clips.first()) {
            (next.track, next.clip) = (i, j);
        }
        let base = std::mem::replace(&mut self.now, next);
        self.saying = Some(match takes {
            1 => say("Record a take").into(),
            n => told!("Record {n} takes", n),
        });
        self.commit(base);
        self.saying = None;
        self.write_on();
        if !raw.is_empty() {
            // Nothing but this program has the notes, so a copy is made soon.
            self.panel.soon();
        }
        self.quantize_new(&raw, &keys)?;
        // The lanes show what has just been played.
        self.arrange.lanes_of.take = usize::MAX;
        self.lanes_tidy();
        if whole {
            self.start = 0;
            self.span = self.song();
        }
        self.arrange_refresh();
        let on = match &names[..] {
            [one] => one.clone(),
            all => arrange::count(all.len(), "track"),
        };
        let takes = arrange::count(takes, "take");
        let lost = match pass.lost {
            0 => String::new(),
            n => told!("   •   {n} frames were lost", n),
        };
        self.status = said!("{takes} kept on {on}{lost}   •   Ctrl+Z to undo", takes, on, lost);
        Ok(())
    }
    /// Move what was just played to the grid that the settings ask for, as a
    /// step of its own. Undone, it is as it was played.
    fn quantize_new(&mut self, tracks: &[usize], clips: &[(usize, usize)]) -> Result<()> {
        let (grid, name) = GRIDS[self.recorder().grid as usize % GRIDS.len()];
        if grid == 0 || tracks.is_empty() {
            return Ok(());
        }
        let mut next = self.now.clone();
        for &(i, j) in clips.iter().filter(|c| tracks.contains(&c.0)) {
            next.session
                .quantize_take(i, session::takes::Place::Clip(j), grid)?;
        }
        let base = std::mem::replace(&mut self.now, next);
        self.saying = Some(told!("Quantize the take to {name}", name));
        self.commit_step(base);
        self.saying = None;
        Ok(())
    }

    // ----------------------------------------------------------- afterwards

    /// Make a clip of the last phrase that was played while nothing recorded, on
    /// every track that a recording would have written it to.
    pub fn capture_phrase(&mut self) -> Result<()> {
        ensure!(!self.live.running, "Stop the performance first");
        ensure!(!self.capturing(), commands::TAKING);
        let i = self.now.track;
        let tracks = &self.now.session.tracks;
        let notes = |t: &Track| t.lane.records(Holds::Notes);
        let own = tracks.get(i).is_some_and(notes);
        let mut on = self.armed_tracks();
        on.retain(|i| notes(&tracks[*i]));
        if on.is_empty() {
            on.extend(own.then_some(i));
        }
        on.iter().try_for_each(|i| self.recordable(*i))?;
        let mine = |i: usize, p: &Played| self.hears(i, p.slot, p.message);
        let heard = |p: &&Played| on.is_empty() || on.iter().any(|i| mine(*i, p));
        let all: Vec<&Played> = self.tape.played.iter().filter(heard).collect();
        let hit = |p: &Played| matches!(p.message, LiveMidi::On { velocity: 1.., .. });
        // Back from the last key to the last long rest.
        let last = all.iter().rposition(|p| hit(p));
        let last = last.context("No notes were played since the last recording")?;
        let mut first = last;
        for k in (0..last).rev() {
            if all[first].at.saturating_duration_since(all[k].at) > REST {
                break;
            }
            first = k;
        }
        while !hit(all[first]) {
            first += 1;
        }
        let until = all[last].at + LONG;
        let phrase: Vec<&Played> = all[first..]
            .iter()
            .take_while(|p| p.at <= until)
            .copied()
            .collect();
        let began = all[first].at;
        let place = all[first].frame;
        let s = &self.now.session;
        // Played along, it lies where it was heard. Otherwise its first note
        // begins the bar of the playhead.
        let at = place.map_or(self.cursor, |f| f as u64);
        let map = s.sections();
        let zero = tempo::last_line(&map, at, Section::measure) as f64;
        let lead = place.map_or(0., |f| f - zero);
        let frame =
            |t: Instant| t.saturating_duration_since(began).as_secs_f64() * RATE as f64 + lead;
        let over = phrase.last().map_or(0., |p| frame(p.at));
        let mut line = tempo::next_line(&map, zero as u64, Section::measure);
        while (line as f64) < zero + over && line < MAX_FRAMES {
            line = tempo::next_line(&map, line, Section::measure);
        }
        let long = line - zero as u64;
        let fresh = tempo::at(&map, at).bpm_at(at);
        let start = zero.round() as u64;
        ensure!(start + long <= MAX_FRAMES, "At timeline limit");
        let mut shots: Vec<(Option<usize>, Shot)> = vec![];
        // Nobody is asked about a track that is yet to be.
        let none = on.is_empty().then_some(None);
        for track in none.into_iter().chain(on.iter().copied().map(Some)) {
            let bpm = track.map_or(fresh, |i| self.keys_like(&s.tracks[i]).0);
            let bend = track.and_then(|i| {
                let q = s.tracks[i].lane.sequence.as_ref()?;
                q.patch.as_ref()?.bend_range()
            });
            let own = phrase.iter().filter(|p| track.is_none_or(|i| mine(i, p)));
            let own = own.map(|p| (frame(p.at), p.message, p.pull));
            let there = |f: f64| (zero + f).round().max(0.) as u64;
            let own = self.corrected(track.unwrap_or(usize::MAX), own, there);
            let ticks = s.counter(bpm, zero as u64);
            let notes = struck(own.into_iter(), (0, long), &ticks, bend.unwrap_or(2.), true)?;
            if notes.is_empty() {
                continue;
            }
            let mut take = Take {
                notes,
                ..Take::default()
            };
            if let Some(i) = track {
                self.unswing(&mut take.notes, &s.tracks[i], start)?;
            }
            let shot = Shot {
                start,
                len: long,
                take,
                over: !self.recorder().replace,
            };
            shots.push((track, shot));
        }
        ensure!(
            !shots.is_empty(),
            "No notes were played since the last recording"
        );
        let count = shots.iter().map(|s| s.1.take.notes.len()).sum();
        let mut hits: Vec<(usize, usize)> = vec![];
        let like = self.usual_piece(Kind::Instrument).ok().flatten();
        let old = self.names_clips().then(|| self.now.session.clone());
        self.arrange_change("Capture what was played", |s| {
            for (track, shot) in shots {
                let i = match track {
                    Some(i) => i,
                    None => {
                        ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
                        let seq = session::Sequence::new(fresh, 1);
                        match &like {
                            Some(like) => {
                                let i = Self::usual_into(s, Kind::Instrument, like)?;
                                s.tracks[i] = s.tracks[i].playing(seq)?;
                                s.tracks[i].lane.name = say("MIDI take").into();
                            }
                            None => s.tracks.push(session::sequence_track(
                                say("MIDI take").into(),
                                seq,
                                Voice::Saw,
                                0,
                                &[],
                            )?),
                        }
                        s.tracks.last_mut().unwrap().lane.clips = vec![Clip::blank()];
                        s.tracks.len() - 1
                    }
                };
                controls(&mut s.tracks[i], std::slice::from_ref(&shot));
                let j = s.lay_passes(i, &[shot])?;
                hits.push((i, j.first().copied().unwrap_or(0)));
            }
            if let Some(old) = &old {
                clips::patterns::name_fresh(s, old, &hits);
            }
            Ok(())
        })?;
        (self.now.track, self.now.clip) = hits[0];
        self.tape.played.clear();
        let tracks: Vec<usize> = hits.iter().map(|h| h.0).collect();
        self.quantize_new(&tracks, &hits)?;
        self.rebuild()?;
        self.status = said!(
            "{what} captured   •   Ctrl+Z to undo",
            what = arrange::count(count, "note")
        );
        Ok(())
    }

    /// These takes are in the project now, and nowhere else.
    pub(super) fn takes_unsaved(&mut self, j: journal::Open) {
        self.tape.unsaved.push((self.key, j));
    }
    /// A file or a recovery copy of this project has all of its takes, or it
    /// was closed without them.
    pub(super) fn takes_settled(&mut self, key: Option<u64>) {
        let (done, rest) = std::mem::take(&mut self.tape.unsaved)
            .into_iter()
            .partition(|u| key.is_none_or(|k| k == u.0));
        self.tape.unsaved = rest;
        let done: Vec<(u64, journal::Open)> = done;
        done.into_iter().for_each(|u| u.1.close());
    }
    /// Look for takes that a program has left when it died.
    pub(super) fn takes_left(&mut self) {
        let Ok(dir) = self.place("Takes") else {
            return;
        };
        journal::sweep(&dir);
        self.tape.left = journal::left(&dir);
        let count: usize = self.tape.left.iter().map(|l| l.1.lanes.len()).sum();
        if count > 0 {
            self.status = said!(
                "{what} left by a program that ended early   •   Recover on the Takes page",
                what = arrange::count(count, "take")
            );
        }
    }
    /// Put them on new tracks, where they were being recorded.
    pub fn takes_recover(&mut self) -> Result<()> {
        ensure!(!self.tape.left.is_empty(), "No takes were left behind");
        self.editable()?;
        let left = std::mem::take(&mut self.tape.left);
        let mut lost = vec![];
        let (mut found, mut known) = (0, 0);
        let has = |s: &Session, name: &str| {
            let clips = s.tracks.iter().flat_map(|t| {
                let slots = t.lane.slots.iter().flatten().flatten();
                t.lane.clips.iter().chain(slots)
            });
            let mut takes = clips.flat_map(|c| &c.takes).flat_map(|t| &t.takes);
            takes.any(|t| t.file == name)
        };
        let done = self.arrange_change("Recover takes", |s| {
            for (_, j) in &left {
                let lap = j.lap.map(|(from, to)| Lap { from, to });
                let lap = lap.filter(|l| l.from < l.to);
                for e in &j.lanes {
                    let name = e.file.file_name().unwrap_or_default();
                    if has(s, &name.to_string_lossy()) {
                        // A copy of the project had it already.
                        known += 1;
                        continue;
                    }
                    let t = match audio::takes::journal::read(e) {
                        Ok(t) => t,
                        Err(why) => {
                            lost.push(told!("{why:#}", why));
                            continue;
                        }
                    };
                    ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
                    let place = e.place.max(0) as u64;
                    let end = (e.place + t.media.frames as i64).max(0) as u64;
                    let begin = j.start.max(place);
                    let mut t = t;
                    t.lane.name = e.name.clone();
                    t.lane.clips = vec![Clip::blank()];
                    let file = e.file.file_name().unwrap_or_default();
                    let shot = |(from, start, len): (u64, u64, u64)| Shot {
                        start,
                        len,
                        take: Take {
                            from: Some((from as i64 - e.place) as u64),
                            file: file.to_string_lossy().into_owned(),
                            ..Take::default()
                        },
                        over: false,
                    };
                    let parts = stretches(begin, end, lap, j.punch);
                    let shots: Vec<Shot> = parts.into_iter().map(shot).collect();
                    s.tracks.push(t);
                    let i = s.tracks.len() - 1;
                    if s.lay_passes(i, &shots)?.is_empty() {
                        s.tracks.pop();
                        lost.push(told!("Nothing usable in {file}", file = e.file.display()));
                        continue;
                    }
                    found += 1;
                }
            }
            ensure!(
                found + known > 0,
                "No take could be read: {lost}",
                lost = lost.join(", ")
            );
            Ok(())
        });
        if let Err(e) = done {
            self.tape.left = left;
            return Err(e);
        }
        for (path, j) in left {
            // They are only safe again once this project is saved.
            self.tape
                .unsaved
                .push((self.key, journal::Open::adopt(path, j)?));
        }
        if found == 0 {
            self.status = say("The project has these takes already").into();
            return Ok(());
        }
        self.status = counted!(
            found,
            "{n} take recovered onto a new track   •   Ctrl+Z to undo",
            "{n} takes recovered onto new tracks   •   Ctrl+Z to undo"
        ).into();
        Ok(())
    }
}
/// Give the instrument outside of a track the controllers that were recorded,
/// so that they can be played back.
fn controls(t: &mut Track, shots: &[Shot]) {
    let Some(out) = &mut t.lane.midi.output else {
        return;
    };
    for c in shots.iter().flat_map(|s| &s.take.lines) {
        let Param::Control(n) = c.param else { continue };
        if !out.controls.iter().any(|x| x.0 == n) && out.controls.len() < 128 {
            let first = c.points.first().map_or(0., |p| p.value);
            out.controls.push((n, (first * 127.).round() as u8));
        }
    }
}
/// Lay another round over the first one.
fn merge(first: &mut Shot, start: u64, len: u64, take: Take, ticks: impl Fn(u64, u64) -> u32) {
    let end = (first.start + first.len).max(start + len);
    if start < first.start {
        let by = ticks(start, first.start);
        first.take.notes.iter_mut().for_each(|n| n.tick += by);
        for p in first.take.lines.iter_mut().flat_map(|c| &mut c.points) {
            p.at += first.start - start;
        }
        first.start = start;
    }
    first.len = end - first.start;
    let by = ticks(first.start, start);
    let notes = &mut first.take.notes;
    notes.extend(take.notes.into_iter().map(|n| Note {
        tick: n.tick + by,
        ..n
    }));
    notes.sort_unstable();
    notes.dedup_by(|b, a| {
        let same = (a.tick, a.key) == (b.tick, b.key);
        if same {
            a.len = a.len.max(b.len);
        }
        same
    });
    for c in take.lines {
        // The last round that moved a control is the one that counts.
        first.take.lines.retain(|x| x.param != c.param);
        let mut c = c;
        c.points
            .iter_mut()
            .for_each(|p| p.at += start - first.start);
        first.take.lines.push(c);
    }
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;
