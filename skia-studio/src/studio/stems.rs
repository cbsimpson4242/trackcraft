// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking clips of audio apart. The work itself is in `session::stems`.
//!
//! Splits wait in line and are worked out one after the other on a thread of
//! their own, while everything else goes on. Each goes into the project in one
//! step, wherever its clips are by then. A project that is saved meanwhile
//! notes what is still to be done, and whoever opens it begins that again.
use super::{arrange::On, bounce::Print, *};
use crate::bridge::Tool;
use session::{
    stems::{
        hook::{self, Hook},
        place::{Order, Plan, Split, What},
        Quality, Ways,
    },
    stretch::Progress,
    Clip, Track,
};
use std::{collections::VecDeque, sync::Arc};

/// How this user takes sound apart. Kept with the settings of the program, so
/// that no project can name a program to run.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ways: Ways,
    pub quality: Quality,
    /// Does it in place of what is built in.
    pub program: Option<PathBuf>,
}

/// A split that waits, with what hardware has played for its notes.
type Waiting = (Arc<Plan>, Print);
/// A split on its way.
struct Running {
    plan: Arc<Plan>,
    /// None once it was collected.
    handle: Option<JoinHandle<Result<Split>>>,
    progress: Arc<Progress>,
    /// The last progress shown, so that newer messages are left alone.
    status: String,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}
#[derive(Default)]
pub(super) struct Splits {
    running: Option<Running>,
    queue: VecDeque<Waiting>,
}

impl Studio {
    fn splitter(&self) -> &Settings {
        &self.shelf.settings.stems
    }
    fn splitter_set(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.shelf.settings.stems);
        self.keep_settings();
    }
    #[cfg(test)]
    pub(super) fn splitter_set_fast(&mut self) {
        self.splitter_set(|s| (s.ways, s.quality) = (Ways::Two, Quality::Fast));
    }
    pub(super) fn splitting(&self) -> bool {
        self.splits.running.is_some() || !self.splits.queue.is_empty()
    }
    /// How far a clip is on its way to stems, or that it waits for that.
    pub fn split_of(&self, t: &Track, c: &Clip) -> Option<Option<u64>> {
        if !self.splitting() {
            return None;
        }
        let now = self.splits.running.as_ref();
        if let Some(r) = now.filter(|r| r.plan.about(t, c)) {
            return Some(Some(r.progress.percent().min(100)));
        }
        let waits = self.splits.queue.iter().any(|p| p.0.about(t, c));
        waits.then_some(None)
    }
    /// What was selected last: marked time on audio tracks, or clips.
    fn split_what(&self) -> Result<What> {
        let s = &self.now.session;
        ensure!(!s.tracks.is_empty(), commands::NO_TRACKS);
        if let (On::Time, Some(range)) = (self.arrange.on, self.arrange.range) {
            let tracks = match &self.arrange.lanes {
                Some(tracks) => tracks.clone(),
                None => self.chosen().0,
            };
            return Ok(What::Range(tracks, range));
        }
        let clips = self.picked();
        ensure!(
            !clips.is_empty(),
            "Select a clip, or mark some time"
        );
        Ok(What::Clips(clips))
    }
    /// Why the selection cannot be taken apart now, as the palette tells it.
    /// The command itself names the track.
    pub(super) fn stems_refusal(&self) -> Option<&'static str> {
        self.stems_held().or_else(|| {
            let none = "Select clips that are heard, or mark time with some in it";
            let order = self.split_order();
            let any = order.and_then(|o| self.now.session.splits(&o));
            any.is_err().then_some(none)
        })
    }
    /// What has to end before anything is split.
    fn stems_held(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        self.now
            .session
            .tracks
            .is_empty()
            .then_some(commands::NO_TRACKS)
    }
    /// What is selected, as the settings of the page have it split.
    fn split_order(&self) -> Result<Order> {
        let set = self.splitter();
        Ok(Order {
            what: self.split_what()?,
            ways: set.ways,
            quality: set.quality,
        })
    }
    /// Take what is selected apart, with the settings of the page.
    pub(super) fn split_go(&mut self) -> Result<()> {
        if let Some(why) = self.stems_held() {
            bail!(why);
        }
        self.release()?;
        self.finish_write();
        if let Some(p) = &self.splitter().program {
            hook::check(p)?;
        }
        let order = self.split_order()?;
        self.split_add(order)
    }
    /// Put a split at the end of the line. Notes with hardware are heard first.
    fn split_add(&mut self, order: Order) -> Result<()> {
        let plan = Arc::new(self.now.session.split_plan(&order)?);
        let mut print = None;
        if let Some((from, sound)) = plan.prints() {
            let names = from.bounce_needs(sound, true)?;
            let again = move |a: &mut Self| a.split_add(order);
            let Some(heard) = self.sound_heard(names, sound.clone(), plan.name(), again)? else {
                return Ok(());
            };
            print = heard.1;
        }
        let waits = self.splitting();
        let name = plan.name();
        self.splits.queue.push_back((plan, print));
        self.split_next()?;
        if waits {
            let n = self.splits.queue.len();
            self.status = said!("{name} is split after {what}", name, what = arrange::count(n, "other"));
        }
        Ok(())
    }
    fn split_next(&mut self) -> Result<()> {
        if self.splits.running.is_some() {
            return Ok(());
        }
        let Some((plan, print)) = self.splits.queue.pop_front() else {
            return Ok(());
        };
        // Where the audio of bounces and takes is.
        let dir = self.place("Takes")?;
        let hook = self.splitter().program.clone().map(Hook::new);
        let progress = Arc::new(Progress::default());
        let (own, shared) = (plan.clone(), progress.clone());
        let handle = std::thread::Builder::new()
            .name("split into stems".into())
            .spawn(move || {
                let run = || own.run(hook.as_ref(), &dir, &shared);
                crate::audio::io::bay::printed(print, run)
            })?;
        let status = told!("Splitting {plan}", plan = plan.name());
        self.status = status.clone().into();
        self.splits.running = Some(Running {
            plan,
            handle: Some(handle),
            progress,
            status,
        });
        Ok(())
    }
    /// Stop the split that is under way, and forget those that wait.
    pub(super) fn split_cancel(&mut self) -> Result<()> {
        let waited = self.splits.queue.len();
        self.splits.queue.clear();
        if let Some(r) = &self.splits.running {
            r.progress.cancel();
            self.status = say("Stopping the split…").into();
        } else if waited == 0 {
            self.status = say("Nothing is being split").into();
        }
        Ok(())
    }
    pub(super) fn split_tick(&mut self) -> Result<()> {
        if let Some(r) = &mut self.splits.running {
            if self.status == r.status && !r.progress.cancelled() {
                let waits = match self.splits.queue.len() {
                    0 => String::new(),
                    n => told!("   •   {n} more after it", n),
                };
                r.status = told!(
                    "Splitting {plan} • {percent}%{waits}",
                    plan = r.plan.name(),
                    percent = r.progress.percent().min(100),
                    waits
                );
                self.status = r.status.clone().into();
            }
        }
        // Not in the middle of something else.
        let held = self.drag.is_some() || self.live.running || self.capturing();
        let held = held || self.wave_active() || self.bounce.is_some();
        let over = |r: &Running| r.handle.as_ref().is_none_or(|h| h.is_finished());
        let ready = |r: &mut Running| over(r) && !held;
        let Some(mut r) = self.splits.running.take_if(ready) else {
            return self.split_next();
        };
        let gone = || Err(anyhow!("The split stopped"));
        let done = r.handle.take().and_then(|h| h.join().ok());
        let done = done.unwrap_or_else(gone);
        if r.progress.cancelled() {
            self.status = say("Cancelled. Nothing changed").into();
            return self.split_next();
        }
        let placed = done.and_then(|split| {
            self.release()?;
            self.finish_write();
            let made = self.arrange_change("Split into stems", |s| s.place_stems(&split))?;
            Ok((split, made))
        });
        let next = self.split_next();
        let (split, made) = placed?;
        self.pick_none();
        let first = made.first().and_then(|m| m.1.first()).copied();
        (self.now.track, self.now.clip) = (first.unwrap_or(0), 0);
        self.reveal_row(session::folders::Row::Track(self.now.track));
        let notes = r.plan.prints().is_some();
        self.status = match split.mono {
            0 if notes => "Split into stems   •   The notes were bounced for it and are silenced   •   Ctrl+Z to undo",
            0 => "Split into stems   •   The original is silenced   •   Ctrl+Z to undo",
            _ if notes => "Split into stems   •   The notes were bounced for it   •   It is mono, so the voice is told by its overtones alone, which is weak",
            _ => "Split into stems   •   This sound is mono, so the voice is told from the rest by its overtones alone, which is weak",
        }
        .into();
        next
    }
    /// What the project's file is to hold: the project, and what is still to be
    /// done to it.
    pub(super) fn with_splits(&self, mut s: Session) -> Session {
        let all = self.splits.running.iter().map(|r| &r.plan);
        let all = all.filter(|_| {
            let cancelled = |r: &Running| r.progress.cancelled();
            !self.splits.running.as_ref().is_some_and(cancelled)
        });
        let all = all.chain(self.splits.queue.iter().map(|p| &p.0));
        s.stems.waiting = all.filter_map(|p| s.split_again(p).ok()).collect();
        s
    }
    /// Begin again with what a file says was under way.
    pub(super) fn split_resume(&mut self) {
        let waiting = std::mem::take(&mut self.now.session.stems.waiting);
        for order in waiting {
            let Ok(plan) = self.now.session.split_plan(&order) else {
                continue;
            };
            // What hardware is to play for it is nobody's choice while a
            // project opens.
            let needs = |(from, order): (&Session, &_)| from.bounce_needs(order, true).is_ok_and(|n| n.is_empty());
            if plan.prints().is_none_or(needs) {
                self.splits.queue.push_back((Arc::new(plan), None));
            }
        }
    }

    // ------------------------------------------------------------------ page

    pub(super) fn split_program_ask(&mut self) {
        let now = self.splitter().program.clone();
        let text = now.map_or(String::new(), |p| p.display().to_string());
        self.enter(
            entry::What::Splitter,
            "Program that splits audio into stems",
            text,
            "A full path. Nothing uses what is built in",
        );
    }
    pub(super) fn split_program_set(&mut self, text: &str) -> Result<()> {
        let program = match text {
            "" => None,
            text => {
                let path = PathBuf::from(text);
                hook::check(&path)?;
                Some(path)
            }
        };
        self.status = match &program {
            None => say("Stems are split with what is built in").into(),
            Some(p) => said!("Stems are split by {what}", what = saving::short(p)),
        };
        self.splitter_set(|s| s.program = program);
        Ok(())
    }
    pub(super) fn split_rows(&self) -> Vec<Tool> {
        let set = self.splitter();
        let g = "Stems";
        let running = self.splits.running.as_ref();
        let program = match &set.program {
            Some(p) => saving::short(p),
            None => say("Built in").into(),
        };
        vec![
            tool(g, "Split into stems", self.key_text("stems.split"), false),
            tool(g, "Parts", set.ways.name(), set.ways != Ways::Four),
            tool(
                g,
                "Split quality",
                set.quality.name(),
                set.quality != Quality::Normal,
            ),
            tool(g, "Split with", program, set.program.is_some()),
            tool(
                g,
                "Cancel split",
                running.map_or(say("Idle").into(), |r| {
                    told!("{percent}%", percent = r.progress.percent().min(100))
                }),
                self.splitting(),
            ),
        ]
    }
    pub(super) fn split_row(&mut self, k: usize, d: i32) -> Result<()> {
        fn turn<T: Copy + PartialEq>(all: &[T], now: T, d: i32) -> T {
            let at = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
            all[(at + d).rem_euclid(all.len() as i32) as usize]
        }
        match k {
            0 => self.split_go()?,
            1 => {
                self.splitter_set(|s| s.ways = turn(&Ways::ALL, s.ways, d));
                self.status = match self.splitter().ways {
                    Ways::Two => "Drums, and everything else on one track",
                    Ways::Four => "Drums, bass, voice and the rest",
                    Ways::Five => "Of the rest, what holds on goes to a track of its own",
                }
                .into();
            }
            2 => {
                self.splitter_set(|s| s.quality = turn(&Quality::ALL, s.quality, d));
                self.status = match self.splitter().quality {
                    Quality::Fast => "Coarse and quick, for a first look",
                    Quality::Normal => "Looks at the sound twice",
                    Quality::Careful => "Looks three times in finer steps. Takes about three times as long, for a small gain",
                }
                .into();
            }
            3 => self.split_program_ask(),
            _ => self.split_cancel()?,
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "stems/tests.rs"]
mod tests;
