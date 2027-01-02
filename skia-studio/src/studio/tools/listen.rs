// SPDX-License-Identifier: GPL-3.0-or-later
//! The audition tool. Whatever is under the pointer is heard while the button
//! is down, and nothing in the project changes: a clip of the arrangement from
//! that place, a slot of the launcher, a result of the browser, and on the
//! piano roll the notes under a line, either all that lie under it or the clip
//! as it plays on from there.
//!
//! Clips and results are previews (`browser/hear.rs`), single notes go through
//! the MIDI monitor. Both are heard in the cue output if there is one, and in
//! the mix if not, and neither reaches a take or an export.
use super::*;
use crate::audio::{automation::Owner, preview::Show};
use browser::hear::shown;
use session::{
    folders,
    preset::{
        content::{ClipSound, Spot, TrackSound},
    },
};
use std::time::Duration;

/// A note that a quick pointer has jumped over is heard for so long.
const PASSING: Duration = Duration::from_millis(120);
/// Notes that a command strikes, without a key to let go of.
const STRUCK: Duration = Duration::from_millis(700);

/// What can be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Clip(usize, usize),
    Slot(usize, usize),
    /// A result, by its place in view.
    Result(u16),
    /// The piano roll, with everything under the line at once.
    Line,
    /// The clip on the piano roll, from this step of the grid on.
    Roll(u64),
    /// The clip in the audio editor.
    Open,
}
/// The tool at work.
pub(in crate::studio) struct Listen {
    now: Option<Heard>,
    /// Alt was down: clips from their beginning, and notes the other way.
    second: bool,
    /// It began with a key, so the pointer has nothing to do with it.
    keys: bool,
    /// Where the line is, or where playing began in the clip, in ticks.
    tick: f64,
    /// The frame of the song that it began at.
    from: u64,
    /// Notes that sound, by number and key. Some are let go by themselves.
    notes: Vec<(usize, u8, Option<Instant>)>,
    until: Option<Instant>,
}
impl Listen {
    fn new(second: bool, keys: bool) -> Self {
        Self {
            now: None,
            second,
            keys,
            tick: 0.,
            from: 0,
            notes: vec![],
            until: None,
        }
    }
}

/// One clip of a song with the sound of its track, and nothing else. It lies
/// at `place`, and is heard from `from` on up to its end.
fn alone(song: &Session, track: usize, c: &session::Clip, place: u64, from: u64) -> Result<Show> {
    let mut s = browser::take::frame_of(song);
    let mut sound = TrackSound::of(song, track)?;
    (sound.lane.mute, sound.lane.solo) = (false, false);
    let top = folders::Place {
        folder: 0,
        index: 0,
    };
    s.put_track(&sound, top)?;
    let mut part = ClipSound::to_hear(song, track, c)?;
    part.clip.off = false;
    let (track, clip, _) = s.hear_clip(&part, Spot::Song(Some(0), place))?;
    s.conform()?;
    let c = &s.tracks[track].lane.clips[clip.unwrap_or(0)];
    let from = from.clamp(c.start, c.end().saturating_sub(1));
    let len = c.end() - from;
    Ok(shown(s, from, len))
}

impl Studio {
    /// The tool is in hand where clips are.
    pub(in crate::studio) fn listening(&self) -> bool {
        self.hands.arrange == Tool::Audition
    }
    /// The frame under a place in the lanes, on no line of the grid.
    fn frame_under(&self, x: f32) -> u64 {
        let Some(h) = self.ruler() else {
            return self.cursor;
        };
        let share = ((x - h.x) / h.w).clamp(0., 1.);
        self.start + (f64::from(share) * self.span as f64) as u64
    }
    fn heard_under(&self, x: f32, y: f32) -> Option<Heard> {
        let a = self.hit(x, y)?.action;
        Some(match a {
            Clip(i, j) | Left(i, j) | Right(i, j) | FadeIn(i, j) | FadeOut(i, j) => {
                Heard::Clip(i, j)
            }
            Action::Event(events::Part::Clip(i, j)) => Heard::Clip(i, j),
            Grid(launch::Part::Cell(i, j) | launch::Part::Play(i, j)) => Heard::Slot(i, j),
            Action::Library(browser::Part::Row(n)) => Heard::Result(n),
            _ => return None,
        })
    }
    /// The editor whose audition tool a press on this would use, and whether it
    /// does the second of its two things.
    pub(in crate::studio) fn listens_to(&self, a: Action) -> Option<(Editor, bool)> {
        let m = self.midi.roll.mods;
        match a {
            Grid(launch::Part::Cell(..) | launch::Part::Play(..))
            | Action::Library(browser::Part::Row(_)) => {
                let on = self.listening() && !m.ctrl && !self.touch_erases();
                on.then_some((Editor::Arrange, m.alt))
            }
            _ => match self.tool_at(a)? {
                (editor, Tool::Audition, second) => Some((editor, second)),
                _ => None,
            },
        }
    }
    /// A press that is for this tool, if it is in hand there. Ctrl lets the
    /// pointer have it, as with every tool.
    pub(in crate::studio) fn listen_try(&mut self, hit: Hit, x: f32, y: f32) -> Option<Result<()>> {
        let (editor, second) = self.listens_to(hit.action)?;
        self.hands.at = (x, y);
        self.hands.masked = (false, false);
        Some(match editor {
            Editor::Notes => self.listen_roll(second, x),
            Editor::Audio => self.listen_wave(second, hit, x),
            _ => self.listen_press(second, x, y),
        })
    }
    /// The button went down on the clip in the audio editor.
    fn listen_wave(&mut self, second: bool, hit: Hit, x: f32) -> Result<()> {
        let mut l = Listen::new(second, false);
        let at = match hit.action {
            Action::Event(_) => {
                let s = self.events_scene()?;
                let stage = self.events_stage().context("Nothing to hold here")?;
                (stage.at(x) as i64 - s.c.offset as i64).max(0) as u64
            }
            _ => self.wave.frame(self.wave_area()).time(x).max(0.) as u64,
        };
        self.listen_open(&mut l, at)?;
        self.hands.stroke = Some(Stroke::Listen(l));
        Ok(())
    }
    /// The clip in the audio editor, from so many frames behind its start.
    fn listen_open(&mut self, l: &mut Listen, at: u64) -> Result<()> {
        l.now = Some(Heard::Open);
        let at = if l.second { 0 } else { at };
        let slot = self.midi.sheet.slot;
        let track = slot.map_or(self.now.track, |s| s.0);
        let t = self.now.session.tracks.get(track);
        let lane = &t.context("Select a clip")?.lane;
        let (c, place) = match slot {
            Some((_, j)) => (lane.slot(j), self.cursor),
            None => {
                let c = lane.clips.get(self.now.clip);
                (c, c.map_or(0, |c| c.start))
            }
        };
        let c = c.cloned().context("Select a clip")?;
        l.from = place + at.min(c.len.saturating_sub(1));
        self.listen_clip(track, c, Some(place), l.from)
    }
    /// The button went down somewhere else than on the piano roll.
    pub(in crate::studio) fn listen_press(&mut self, second: bool, x: f32, y: f32) -> Result<()> {
        let mut l = Listen::new(second, false);
        l.now = self.heard_under(x, y);
        let done = self.listen_to(&mut l, Some(x));
        if l.now.is_none() {
            self.status = say("Hold the button on a clip, a slot or a result to hear it").into();
        }
        self.hands.stroke = Some(Stroke::Listen(l));
        done
    }
    /// The button went down among the notes.
    pub(super) fn listen_roll(&mut self, second: bool, x: f32) -> Result<()> {
        self.roll_sync();
        ensure!(self.midi.roll.ready(), "Open a clip of notes first");
        let tick = self.midi.roll.frame(self.roll_grid()).tick(x);
        let mut l = Listen::new(second, false);
        l.tick = tick;
        let done = self.listen_line_at(&mut l, tick, true);
        self.hands.stroke = Some(Stroke::Listen(l));
        done
    }
    /// Notes are heard as they come and not all at once.
    fn listens_in_time(&self, l: &Listen) -> bool {
        self.midi.roll.tools.in_time != l.second
    }
    pub(super) fn listen_stroke(&mut self, l: &mut Listen, x: f32, y: f32) {
        if l.keys {
            return;
        }
        let done = match l.now {
            Some(Heard::Line | Heard::Roll(_)) => {
                let tick = self.midi.roll.frame(self.roll_grid()).tick(x);
                self.listen_line_at(l, tick, false)
            }
            Some(Heard::Open) => Ok(()),
            // On the same thing it goes on, wherever the pointer is on it.
            _ => match self.heard_under(x, y) {
                under if under == l.now => Ok(()),
                under => {
                    l.now = under;
                    self.listen_to(l, Some(x))
                }
            },
        };
        if let Err(e) = done {
            self.status = said!("{e:#}", e);
        }
    }
    /// Let go: silence, at once.
    pub(super) fn listen_done(&mut self, mut l: Listen) {
        match l.now {
            Some(Heard::Line) => self.listen_notes(&mut l, &[]),
            _ => self.hear_stop(),
        }
    }
    /// From time to time, for what ends by itself.
    pub(in crate::studio) fn listen_tick(&mut self) {
        // The stroke of another tool stays where it is.
        let own = |s: &mut Stroke| matches!(s, Stroke::Listen(_));
        let Some(Stroke::Listen(mut l)) = self.hands.stroke.take_if(own) else {
            return;
        };
        let now = Instant::now();
        if !l.notes.is_empty() {
            // The output for previews stays open as long.
            self.tools_awake();
        }
        if l.notes.iter().any(|n| n.2.is_some_and(|t| t <= now)) {
            let kept = l.notes.iter().filter(|n| n.2.is_none_or(|t| t > now));
            let kept: Vec<_> = kept.map(|n| (n.0, n.1, 0, n.2)).collect();
            self.listen_notes(&mut l, &kept);
        }
        // A key that is down goes on, and so does the pointer.
        let ended = l.keys && !matches!(l.now, Some(Heard::Line)) && self.hearing().is_none();
        let due = l.until.is_some_and(|t| t <= now) && !self.hands.loans.sounding();
        if due || ended {
            return self.listen_done(l);
        }
        self.hands.stroke = Some(Stroke::Listen(l));
    }
    /// Let what is under the pointer or the cursor be heard.
    fn listen_to(&mut self, l: &mut Listen, x: Option<f32>) -> Result<()> {
        let song = &self.now.session;
        let (track, clip, place, from) = match l.now {
            None => {
                self.hear_stop();
                return Ok(());
            }
            Some(Heard::Clip(i, j)) => {
                let c = song.tracks[i].lane.clips[j].clone();
                let at = x.map_or(self.cursor, |x| self.frame_under(x));
                let from = match l.second {
                    true => c.start,
                    false => at.clamp(c.start, c.end().saturating_sub(1)),
                };
                (i, c, None, from)
            }
            Some(Heard::Slot(i, j)) => {
                let slot = song.tracks.get(i).and_then(|t| t.lane.slot(j)).cloned();
                let Some(c) = slot else {
                    self.hear_stop();
                    self.status = say("This slot is empty").into();
                    return Ok(());
                };
                (i, c, Some(self.cursor), self.cursor)
            }
            Some(Heard::Result(n)) => {
                let at = self.browser.top + n as usize;
                let found = self.browser.found.as_ref().and_then(|f| f.item(at));
                let item = found.context("Choose a result first")?.clone();
                self.browser.at = at;
                return self.hear_item(item);
            }
            Some(Heard::Line | Heard::Roll(_) | Heard::Open) => return Ok(()),
        };
        l.from = from;
        self.listen_clip(track, clip, place, from)
    }
    fn listen_clip(
        &mut self,
        track: usize,
        c: session::Clip,
        place: Option<u64>,
        from: u64,
    ) -> Result<()> {
        ensure!(!c.is_blank(), "This clip is empty");
        let (song, place) = (self.now.session.clone(), place.unwrap_or(c.start));
        let name = self.owner_name(Owner::Track(track));
        self.status = said!("Audition   •   {name}", name);
        self.hear_now(name, move || alone(&song, track, &c, place, from))
    }

    // --------------------------------------------------------------- notes

    /// The line is at a tick of the piano roll.
    fn listen_line_at(&mut self, l: &mut Listen, tick: f64, begins: bool) -> Result<()> {
        let roll = &self.midi.roll;
        let tick = tick.clamp(0., f64::from(roll.ticks()) - 1.);
        if !self.listens_in_time(l) {
            let old = if begins { tick } else { l.tick };
            (l.now, l.tick) = (Some(Heard::Line), tick);
            self.listen_sweep(l, old, tick);
            return Ok(());
        }
        // It plays on from where it is, until the line goes to another step.
        let step = (tick / f64::from(roll.grid.max(1))) as u64;
        let next = Some(Heard::Roll(step));
        if l.now == next {
            return Ok(());
        }
        (l.now, l.tick) = (next, tick);
        let track = self.now.track;
        if let Some((track, j)) = self.midi.sheet.slot {
            let t = self.now.session.tracks.get(track);
            let c = t.and_then(|t| t.lane.slot(j)).cloned();
            let c = c.context("This slot is empty")?;
            let map = self.now.session.sections();
            let first = self.midi.roll.window.map_or(0., |w| w.0);
            let beats = (tick - first).max(0.) / session::PPQ as f64;
            let zero = session::tempo::beat(&map, self.cursor as f64);
            l.from = session::tempo::place(&map, zero + beats).round() as u64;
            return self.listen_clip(track, c, Some(self.cursor), l.from);
        }
        let from = self.roll_frame(tick);
        let from = from.inspect_err(|_| self.hear_stop())?;
        let t = &self.now.session.tracks[track];
        let own = |c: &&session::Clip| {
            t.keys(c) && !c.is_blank() && c.start <= from && from < c.end()
        };
        let clips = &t.lane.clips;
        let c = clips.get(self.now.clip).filter(own);
        let c = c.or_else(|| clips.iter().rev().find(own)).cloned();
        l.from = from;
        self.listen_clip(
            track,
            c.context("This clip does not play that position")?,
            None,
            from,
        )
    }
    /// The line went from one tick to another. What lies under it sounds, and
    /// what it went over in between is struck.
    fn listen_sweep(&mut self, l: &mut Listen, old: f64, tick: f64) {
        let deck = self.midi.roll.deck();
        let (a, b) = (old.min(tick), old.max(tick));
        let mut want = vec![];
        for (i, n) in self.midi.roll.notes().iter().enumerate() {
            let own = deck.card(n.ops.layer);
            if n.ops.mute || own.is_some_and(|c| c.track != self.now.track) {
                continue;
            }
            let (from, to) = (f64::from(n.tick), f64::from(n.tick + n.len));
            let key = deck.real(n.key);
            let had = l.notes.iter().find(|h| h.0 == i);
            if from <= tick && tick < to {
                want.push((i, key, n.velocity, None));
            } else if had.is_none() && from <= b && a < to {
                want.push((i, key, n.velocity, Some(Instant::now() + PASSING)));
            } else if let Some(until) = had.and_then(|h| h.2) {
                want.push((i, key, n.velocity, Some(until)));
            }
        }
        self.listen_notes(l, &want);
        let named = self.midi.roll.key_at(tick as u32);
        let keys: Vec<u8> = l.notes.iter().map(|n| n.1).collect();
        let what = match (session::key::chord(&keys, named), keys.len()) {
            (_, 0) => say("No notes").into(),
            (Some(chord), _) => chord,
            (None, _) => {
                let all = keys.iter().map(|k| session::key::note_name(*k, named));
                all.collect::<Vec<_>>().join(" ")
            }
        };
        self.status = said!("{what} at {place}", what, place = self.midi.roll.meters.place(tick as u32));
    }
    /// Let exactly these notes sound: number, key, velocity, and until when.
    fn listen_notes(&mut self, l: &mut Listen, want: &[(usize, u8, u8, Option<Instant>)]) {
        let before = std::mem::take(&mut l.notes);
        let kept = |n: &(usize, u8, Option<Instant>)| want.iter().any(|w| (w.0, w.1) == (n.0, n.1));
        let gone = before.iter().filter(|n| !kept(n)).map(|n| n.1);
        let new = want.iter().filter(|w| !before.iter().any(|n| (n.0, n.1) == (w.0, w.1)));
        let new: Vec<(u8, u8)> = new.map(|w| (w.1, w.2)).collect();
        self.tools_change(&gone.collect::<Vec<_>>(), &new);
        l.notes = want.iter().map(|w| (w.0, w.1, w.3)).collect();
    }

    // ---------------------------------------------------------------- keys

    /// The tool is used with a key: at the playhead, on the slot that has the
    /// focus, or at the note cursor. Again while it sounds is silence.
    pub(super) fn listen_use(&mut self, editor: Editor, second: bool) -> Result<()> {
        let mut l = Listen::new(second, true);
        match editor {
            Editor::Notes => {
                self.roll_sync();
                ensure!(self.midi.roll.ready(), "Open a clip of notes first");
                let tick = f64::from(self.midi.roll.cursor.0);
                self.listen_line_at(&mut l, tick, true)?;
                if l.now == Some(Heard::Line) {
                    l.until = Some(Instant::now() + STRUCK);
                }
            }
            Editor::Audio => {
                let at = match self.events_shown() || self.events_focused() {
                    true => {
                        let s = self.events_scene()?;
                        let at = Self::events_fold(&s, self.events_cursor(&s)) as i64;
                        (at - s.c.offset as i64).max(0) as u64
                    }
                    false => self.wave.cursor.max(0.) as u64,
                };
                self.listen_open(&mut l, at)?;
            }
            _ if self.grid_ready() && !self.arrange.focus => {
                l.now = Some(Heard::Slot(self.now.track, self.live.slot));
                self.listen_to(&mut l, None)?;
            }
            _ => {
                let track = self.now.track;
                let clip = self.clip_seen(track, self.cursor);
                let clip = clip.context("No clip at the playhead on this track")?;
                l.now = Some(Heard::Clip(track, clip));
                self.listen_to(&mut l, None)?;
            }
        }
        self.hands.stroke = Some(Stroke::Listen(l));
        Ok(())
    }
    /// It sounds because of a key, so the pointer is free.
    pub(super) fn listens_alone(&self) -> bool {
        matches!(&self.hands.stroke, Some(Stroke::Listen(l)) if l.keys)
    }
    /// Whether the tool sounds now.
    pub(in crate::studio) fn listens(&self) -> bool {
        matches!(self.hands.stroke, Some(Stroke::Listen(_)))
    }

    // ------------------------------------------------------------- drawing

    /// What the tool plays, and where in the song it is by now.
    pub fn listen_clip_line(&self) -> Option<(usize, u64)> {
        let Some(Stroke::Listen(l)) = &self.hands.stroke else {
            return None;
        };
        let Some(Heard::Clip(i, _)) = l.now else {
            return None;
        };
        Some((i, l.from + self.listen_gone()?))
    }
    fn listen_gone(&self) -> Option<u64> {
        let heard = self.hearing()?.1;
        Some((heard * session::RATE as f64) as u64)
    }
    /// The line on the piano roll, in ticks.
    pub fn listen_roll_line(&self) -> Option<f64> {
        let Some(Stroke::Listen(l)) = &self.hands.stroke else {
            return None;
        };
        match l.now? {
            Heard::Line => Some(l.tick),
            Heard::Roll(_) => {
                let map = self.now.session.sections();
                let beat = |x: u64| session::tempo::beat(&map, x as f64);
                let gone = self.listen_gone().unwrap_or(0);
                Some(l.tick + (beat(l.from + gone) - beat(l.from)) * session::PPQ as f64)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;
