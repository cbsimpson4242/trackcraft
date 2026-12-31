// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording what leaves the master. While the switch is on, every run of the
//! transport becomes a file. It can go into the project as a track after that.
//!
//! A note in the folder of the takes tells of the file until it is complete, so
//! that the next start of the program can offer what a crash has left.
use super::*;
use audio::{
    performance::Clock,
    takes::{
        journal::{self, Journal},
        mix::{Done, Mix},
        Tap,
    },
};

/// A recording that is running.
struct Running {
    mix: Mix,
    note: journal::Open,
    /// The note has the frame that the file begins with.
    placed: bool,
    lost: u64,
}
/// One that is being given its format.
struct Ending {
    handle: JoinHandle<Result<Option<Done>>>,
    progress: Arc<Progress>,
    note: journal::Open,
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
#[derive(Default)]
pub struct Master {
    pub on: bool,
    now: Option<Running>,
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
    /// Get ready to record a run of the transport, if the switch is on.
    pub(in crate::studio) fn master_open(&mut self) -> Result<Option<Tap>> {
        if !self.printer.master.on {
            return Ok(None);
        }
        let folder = self.bounce_folder()?;
        let title = format!("{} master", self.title);
        let takes = self.place("Takes")?;
        let (tap, mix) = Mix::new(&self.now.session, &folder, &takes, &title)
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
        let start = r.mix.began().map_or(0, |at| clock.timeline(at));
        let spec = self.mastering_spec();
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        let mut mix = r.mix;
        mix.from_sound = self.bouncer().from_sound;
        let from_sound = mix.from_sound;
        let handle = std::thread::Builder::new()
            .name("master file".into())
            .spawn(move || mix.finish(end, spec, &shared))?;
        self.printer.master.ending.push(Ending {
            handle,
            progress,
            note: r.note,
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
            return Ok(());
        };
        p.record_mix(None);
        let (end, clock) = (p.performed(), p.clock());
        self.master_close(end, &clock)
    }
    /// Turn recording of the master on or off, at any time.
    pub(in crate::studio) fn master_toggle(&mut self) -> Result<()> {
        let on = !self.printer.master.on;
        self.printer.master.on = on;
        if !on {
            self.master_part()?;
            self.status = "The master is not recorded any more".into();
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
            None => "The master is recorded to a file from the next start on",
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
                self.status = format!(
                    "Slow disk: {} in the recording of the master, {:.2} s in all   •   Playback goes on",
                    arrange::count(times as usize, "gap"),
                    lost as f64 / RATE as f64
                );
            }
            if r.mix.failed() || r.mix.full() {
                stop = Some(r.mix.failed());
            }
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
        let gone = |_| Err(anyhow::anyhow!("The writer of the recording stopped"));
        // After an error the note stays, for the next start of the program.
        let done = e.handle.join().unwrap_or_else(gone)?;
        e.note.close();
        let Some(done) = done else {
            if e.from_sound {
                self.status = "The master was silent, so there is no recording".into();
            }
            return Ok(());
        };
        let gaps = match done.holes.len() {
            0 => String::new(),
            n => format!(" with {}", arrange::count(n, "gap")),
        };
        self.status = format!(
            "Recorded {}{gaps} to {}   •   {} adds it to the project",
            time(done.frames - done.skipped),
            saving::short(&done.path),
            self.key_text("master.add")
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
            anyhow::bail!(why);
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
            "Recording added, muted so that the song is not doubled   •   Ctrl+Z to undo".into();
        Ok(())
    }
    pub(in crate::studio) fn master_row(&self) -> Tool {
        let m = &self.printer.master;
        let state = match &m.now {
            Some(r) => time(r.mix.written()),
            None if m.on => "Waits for Play".into(),
            None => "Off".into(),
        };
        tool("Master", "Record master", state, m.on)
    }
    pub(super) fn master_rows(&self) -> [Tool; 3] {
        let m = &self.printer.master;
        let last = match &m.last {
            Some(r) if r.added == Some(self.key) => "Added".into(),
            Some(r) => time(r.done.frames - r.done.skipped),
            None => "None yet".into(),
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
        ]
    }
    /// Whether files have the silence ahead of the first sound.
    pub fn master_begin(&mut self) -> Result<()> {
        self.bouncer_set(|s| s.from_sound ^= true);
        self.status = match self.bouncer().from_sound {
            true => "Recordings of the master begin with the first sound in them",
            false => "Recordings of the master begin when the transport starts",
        }
        .into();
        Ok(())
    }
    pub(super) fn master_tool(&mut self, k: usize) -> Result<()> {
        match k {
            0 => self.master_toggle(),
            2 => self.master_begin(),
            _ => self.master_add(),
        }
    }
}
