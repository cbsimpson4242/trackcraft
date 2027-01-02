// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording what leaves the master. It begins and ends with its switch, whether
//! or not the transport runs, and everything that is played meanwhile is in one
//! file, or in one for each run. It can go into the project as a track after
//! that. The file is called as the export page says.
//!
//! A note in the folder of the takes tells of the file until it is complete, so
//! that the next start of the program can offer what a crash has left.
use super::*;
use audio::{
    performance::Clock,
    takes::{
        journal::{self, Journal},
        mix::{join, Done, Mix, Name, Run},
        Tap,
    },
};

/// What one file holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Holds {
    /// Everything until the switch is off, with the time between runs.
    #[default]
    All,
    /// The same without that time.
    Tight,
    /// One run of the transport.
    Run,
}
impl Holds {
    const EVERY: [Self; 3] = [Self::All, Self::Tight, Self::Run];
    fn name(self) -> &'static str {
        match self {
            Self::All => "All until it is off",
            Self::Tight => "All without pauses",
            Self::Run => "One run",
        }
    }
}

/// A recording that is running.
struct Running {
    mix: Mix,
    note: journal::Open,
    /// The note has the frame that the file begins with.
    placed: bool,
    lost: u64,
    /// Silence between the run before and this one.
    wait: u64,
}
/// A run that is over, while the recording goes on.
struct Part {
    run: Run,
    note: journal::Open,
    start: u64,
    /// The frames that were heard, and when that ended.
    frames: u64,
    ended: Instant,
}
/// One that is being given its format.
struct Ending {
    handle: JoinHandle<Result<Option<Done>>>,
    progress: Arc<Progress>,
    notes: Vec<journal::Open>,
    /// Where it began on the timeline.
    start: u64,
    from_sound: bool,
}
struct Recording {
    done: Done,
    start: u64,
    /// The project that has it, by its key.
    added: Option<u64>,
}
impl Master {
    /// Frames so far, with those that a file would have between two runs.
    fn frames(&self) -> u64 {
        let done: u64 = self.parts.iter().map(|p| p.run.wait + p.frames).sum();
        done + self.now.as_ref().map_or(0, |r| r.wait + r.mix.written())
    }
}
#[derive(Default)]
pub struct Master {
    pub on: bool,
    now: Option<Running>,
    parts: Vec<Part>,
    /// What the file will be called, as it was when the first run began.
    name: Option<Name>,
    ending: Vec<Ending>,
    last: Option<Recording>,
}

/// Frames as minutes and seconds.
fn time(frames: u64) -> String {
    let tenths = frames * 10 / RATE as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

impl Studio {
    pub fn master_rolling(&self) -> bool {
        self.printer.master.now.is_some()
    }
    pub(in crate::studio) fn master_ending(&self) -> bool {
        !self.printer.master.ending.is_empty()
    }
    /// What a recording that begins now is called: like an export if there are
    /// names for those that can be used, or else after the project.
    fn master_name(&self) -> Name {
        match self.export_name_at(self.cursor) {
            Ok(Some((scheme, facts))) => Name::Export(scheme, Box::new(facts)),
            _ => Name::Title(told!("{title} master", title = self.title)),
        }
    }
    /// Get ready to record a run of the transport, if the switch is on.
    pub(in crate::studio) fn master_open(&mut self) -> Result<Option<Tap>> {
        if !self.printer.master.on {
            return Ok(None);
        }
        let folder = self.bounce_folder()?;
        let title = told!("{title} master", title = self.title);
        let takes = self.place("Takes")?;
        let mut wait = 0;
        if let Some(last) = self.printer.master.parts.last() {
            if self.bouncer().holds == Holds::All {
                wait = (last.ended.elapsed().as_secs_f64() * RATE as f64) as u64;
            }
            // Nothing holds more than a day. A new file begins then.
            if self.printer.master.frames().saturating_add(wait) >= session::MAX_MEDIA {
                self.master_file()?;
                wait = 0;
            }
        }
        if self.printer.master.parts.is_empty() {
            self.printer.master.name = Some(self.master_name());
        }
        let (tap, mix) = Mix::new(&self.now.session, &folder, &takes)
            .context("The master cannot be recorded there")?;
        let entry = journal::Entry {
            name: title,
            file: mix.path().to_owned(),
            place: self.cursor as i64,
        };
        let note = Journal {
            title: self.title.clone(),
            file: self.file.clone(),
            lanes: vec![entry],
            start: self.cursor,
            ..Journal::default()
        };
        let note = journal::Open::new(&takes, note).inspect_err(|_| {
            let _ = std::fs::remove_file(mix.path());
        })?;
        self.printer.master.now = Some(Running {
            mix,
            note,
            placed: false,
            lost: 0,
            wait,
        });
        Ok(Some(tap))
    }
    /// The transport did not start after all.
    pub(in crate::studio) fn master_undo(&mut self) {
        if let Some(r) = self.printer.master.now.take() {
            let path = r.mix.path().to_owned();
            drop(r.mix);
            let _ = std::fs::remove_file(path);
            r.note.close();
        }
    }
    /// The transport has stopped at a performance frame, or the switch is off.
    pub(in crate::studio) fn master_close(&mut self, end: u64, clock: &Clock) -> Result<()> {
        let Some(r) = self.printer.master.now.take() else {
            return Ok(());
        };
        r.mix.close();
        let began = r.mix.began();
        self.printer.master.parts.push(Part {
            start: began.map_or(0, |at| clock.timeline(at)),
            frames: began.map_or(0, |at| end.saturating_sub(at)),
            ended: Instant::now(),
            note: r.note,
            run: Run {
                mix: r.mix,
                end,
                wait: r.wait,
            },
        });
        match self.printer.master.on && self.bouncer().holds != Holds::Run {
            true => Ok(()),
            false => self.master_file(),
        }
    }
    /// Make a file of the runs that are over.
    pub(in crate::studio) fn master_file(&mut self) -> Result<()> {
        let parts = std::mem::take(&mut self.printer.master.parts);
        // Where the first run that was heard began.
        let first = parts.iter().find(|p| p.frames > 0).or(parts.first());
        let Some(start) = first.map(|p| p.start) else {
            return Ok(());
        };
        let name = self.printer.master.name.take();
        let name = name.unwrap_or_else(|| self.master_name());
        let spec = self.mastering_spec();
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let from_sound = self.bouncer().from_sound;
        let (runs, notes) = parts.into_iter().map(|p| (p.run, p.note)).unzip();
        let handle = std::thread::Builder::new()
            .name("master file".into())
            .spawn(move || join(runs, &name, from_sound, spec, &shared))?;
        self.printer.master.ending.push(Ending {
            handle,
            progress,
            notes,
            start,
            from_sound,
        });
        Ok(())
    }
    pub(super) fn master_cancel(&mut self) -> Result<()> {
        let ending = &self.printer.master.ending;
        ensure!(!ending.is_empty(), "No bounce is running");
        ending.iter().for_each(|e| e.progress.cancel());
        Ok(())
    }
    /// Take the tap out of a running playback and finish the file.
    fn master_part(&mut self) -> Result<()> {
        let Some(p) = &self.play else {
            return self.master_file();
        };
        if self.printer.master.now.is_none() {
            return self.master_file();
        }
        p.record_mix(None);
        let (end, clock) = (p.performed(), p.clock());
        self.master_close(end, &clock)
    }
    /// Turn recording of the master on or off, at any time.
    pub(in crate::studio) fn master_toggle(&mut self) -> Result<()> {
        let on = !self.printer.master.on;
        self.printer.master.on = on;
        if !on {
            let any = self.printer.master.frames() > 0;
            self.master_part()?;
            self.status = match any {
                true => "The recording of the master is being written",
                false => "The master is not recorded any more",
            }
            .into();
            return Ok(());
        }
        // A folder that is gone is found out about now, not at the next start.
        let tap = match self.play.is_some() {
            true => self.master_open(),
            false => self.bounce_folder().map(|_| None),
        };
        if tap.is_err() {
            self.printer.master.on = false;
        }
        let tap = tap?;
        self.status = match &self.play {
            Some(p) => {
                p.record_mix(tap);
                "Recording the master from here on"
            }
            None => match self.bouncer().holds {
                Holds::Run => "Every run of the transport becomes a recording of the master",
                _ => "Recording the master   •   Play and stop as you like until you switch it off",
            },
        }
        .into();
        Ok(())
    }
    pub(super) fn master_tick(&mut self) -> Result<()> {
        let mut stop = None;
        if let Some(r) = &mut self.printer.master.now {
            if let Some(at) = r.mix.began().filter(|_| !r.placed) {
                r.placed = true;
                let clock = self.play.as_ref().map(Playback::clock);
                let at = clock.map_or(at, |c| c.timeline(at));
                r.note.now.start = at;
                r.note.now.lanes[0].place = at as i64;
                // Without it a crash only costs the place, not the sound.
                let _ = r.note.write();
            }
            let (lost, times) = r.mix.lost();
            if lost > r.lost {
                r.lost = lost;
                self.status = said!(
                    "Slow disk: {what} in the recording of the master, {with:.2} s in all   •   Playback goes on",
                    what = arrange::count(times as usize, "gap"),
                    with = lost as f64 / RATE as f64
                );
            }
            if r.mix.failed() || r.mix.full() {
                stop = Some(r.mix.failed());
            }
        }
        if stop.is_none() && self.printer.master.frames() >= session::MAX_MEDIA {
            stop = Some(false);
        }
        if let Some(failed) = stop {
            self.printer.master.on = false;
            self.master_part()?;
            self.status = match failed {
                true => "The recording of the master could not be written   •   Playback goes on",
                false => "The recording of the master is as long as a file can be",
            }
            .into();
        }
        let ending = &mut self.printer.master.ending;
        let Some(k) = ending.iter().position(|e| e.handle.is_finished()) else {
            return Ok(());
        };
        let e = ending.remove(k);
        let gone = |_| Err(anyhow!("The writer of the recording stopped"));
        // After an error the note stays, for the next start of the program.
        let done = e.handle.join().unwrap_or_else(gone)?;
        e.notes.into_iter().for_each(journal::Open::close);
        let Some(done) = done else {
            if e.from_sound {
                self.status = say("The master was silent, so there is no recording").into();
            }
            return Ok(());
        };
        let gaps = match done.holes.len() {
            0 => String::new(),
            n => told!(" with {what}", what = arrange::count(n, "gap")),
        };
        let runs = match done.runs {
            0 | 1 => String::new(),
            n => told!(" in {n} runs", n),
        };
        self.status = said!(
            "Recorded {time}{runs}{gaps} to {what}   •   {key_text} adds it to the project",
            time = time(done.frames - done.skipped),
            runs,
            gaps,
            what = saving::short(&done.path),
            key_text = self.key_text("master.add")
        );
        self.out_made([done.path.clone()]);
        self.printer.master.last = Some(Recording {
            done,
            start: e.start,
            added: None,
        });
        Ok(())
    }
    pub(in crate::studio) fn master_add_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let Some(last) = &self.printer.master.last else {
            return Some("Record the master first");
        };
        (last.added == Some(self.key)).then_some("The last recording was added already")
    }
    /// The last recording as a track of this project.
    pub(in crate::studio) fn master_add(&mut self) -> Result<()> {
        if let Some(why) = self.master_add_refusal() {
            bail!(why);
        }
        let last = self.printer.master.last.take();
        let mut r = last.context("Record the master first")?;
        let name = projects::stem(&r.done.path);
        let place = (r.start, r.done.frames);
        let new = self.arrange_change("Add recording of the master", |s| {
            s.add_recording(&name, &r.done.tape, place, &r.done.holes)
        });
        if new.is_ok() {
            r.added = Some(self.key);
        }
        self.printer.master.last = Some(r);
        (self.now.track, self.now.clip) = (new?, 0);
        self.pick_none();
        self.reveal_row(session::folders::Row::Track(self.now.track));
        self.status =
            say("Recording added, muted so that the song is not doubled   •   Ctrl+Z to undo").into();
        Ok(())
    }
    pub(in crate::studio) fn master_row(&self) -> Tool {
        let m = &self.printer.master;
        let state = match &m.now {
            Some(_) => time(m.frames()),
            None if !m.parts.is_empty() => told!("{time}, waits", time = time(m.frames())),
            None if m.on => say("Waits for Play").into(),
            None => say("Off").into(),
        };
        tool("Master", "Record master", state, m.on)
    }
    pub(super) fn master_rows(&self) -> [Tool; 4] {
        let m = &self.printer.master;
        let last = match &m.last {
            Some(r) if r.added == Some(self.key) => say("Added").into(),
            Some(r) => time(r.done.frames - r.done.skipped),
            None => say("None yet").into(),
        };
        [
            self.master_row(),
            tool("Master", "Add recording", last, false),
            tool(
                "Master",
                "Files begin",
                match self.bouncer().from_sound {
                    true => "With the first sound",
                    false => "With Play",
                },
                self.bouncer().from_sound,
            ),
            tool(
                "Master",
                "One file holds",
                self.bouncer().holds.name(),
                self.bouncer().holds != Holds::All,
            ),
        ]
    }
    /// Whether files have the silence ahead of the first sound.
    pub fn master_begin(&mut self) -> Result<()> {
        self.bouncer_set(|s| s.from_sound ^= true);
        self.status = match self.bouncer().from_sound {
            true => "Recordings of the master begin with the first sound in them",
            false => "Recordings of the master begin with the first start of the transport",
        }
        .into();
        Ok(())
    }
    /// The next choice of what one file holds.
    pub(in crate::studio) fn master_holds(&mut self, d: i32) -> Result<()> {
        self.bouncer_set(|s| s.holds = turn(&Holds::EVERY, s.holds, d));
        let holds = self.bouncer().holds;
        self.status = match holds {
            Holds::All => "One file from switching it on to switching it off, pauses and all",
            Holds::Tight => "One file, where each run follows the one before without a pause",
            Holds::Run => "One file for every run of the transport",
        }
        .into();
        match holds {
            Holds::Run => self.master_file(),
            _ => Ok(()),
        }
    }
    /// What a controller shows: whether it is on, and for how long so far.
    pub(in crate::studio) fn master_told(&self) -> (bool, String) {
        let m = &self.printer.master;
        let long = match m.on {
            true => time(m.frames()),
            false => String::new(),
        };
        (m.on, long)
    }
    pub(super) fn master_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            0 => self.master_toggle(),
            2 => self.master_begin(),
            3 => self.master_holds(d),
            _ => self.master_add(),
        }
    }
}
