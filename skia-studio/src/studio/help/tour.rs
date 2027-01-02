// SPDX-License-Identifier: GPL-3.0-or-later
//! The tour for the first start. Each step opens a page, points at something on
//! it, and waits until the user has done what the card says or goes on. The
//! tour itself only opens pages and moves the focus. What happens to the
//! project, the user does.
use super::*;
use crate::studio::{commands::index, controls::Sheet, layout::Kind as Shape};
use std::time::Duration;

/// Numbers that tell whether something was done since a step began.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Count {
    tracks: usize,
    devices: usize,
    notes: usize,
    levels: f64,
    /// Of the project, and higher after every edit.
    number: u64,
}
struct Step {
    /// Its topic has the title and the text.
    id: &'static str,
    /// Opens the page that it is about.
    begin: fn(&mut Studio) -> Result<()>,
    /// What it points at, the best first.
    at: &'static [fn(&Studio) -> Option<Action>],
    /// The user has done it.
    done: fn(&Studio, &Count) -> bool,
}
fn arrange(a: &mut Studio) -> Result<()> {
    if a.start_shown() {
        // The list of projects lies over what the tour is about.
        a.start_leave()?;
    }
    a.layout_show(Shape::Arrange)
}
fn control(a: &Studio, sheet: Sheet, group: &str, label: &str) -> Option<Action> {
    a.control(sheet, group, label).map(Tool)
}
fn command(id: &str) -> Option<Action> {
    Some(Action::Command(index(id) as u16))
}
const BROWSER: &str = "tour.browser";
const STEPS: &[Step] = &[
    Step {
        id: "tour.welcome",
        begin: |_| Ok(()),
        at: &[],
        done: |_, _| false,
    },
    Step {
        id: "tour.transport",
        begin: arrange,
        // Without a track there is nothing to play, and only Stop can be used.
        at: &[|_| Some(Play), |_| Some(Stop)],
        done: |a, _| a.play.is_some(),
    },
    Step {
        id: "tour.arranger",
        begin: |a| {
            arrange(a)?;
            a.focus_panel();
            Ok(())
        },
        at: &[|_| Some(Seek)],
        done: |a, _| a.arrange.focus,
    },
    Step {
        id: "tour.track",
        begin: |a| {
            arrange(a)?;
            a.focus_panel();
            a.show_control(Sheet::Midi, "Sequence", "New sequence")
                .or_else(|_| a.show_control(Sheet::Midi, "Instrument", "New sequence"))
                .map(|_| ())
        },
        at: &[
            |a| control(a, Sheet::Midi, "Sequence", "New sequence"),
            |a| control(a, Sheet::Midi, "Instrument", "New sequence"),
        ],
        done: |a, c| a.now.session.tracks.len() > c.tracks,
    },
    Step {
        id: "tour.piano",
        begin: |a| {
            arrange(a)?;
            a.focus_panel();
            a.action(Tab(Page::Notes))
        },
        at: &[|_| Some(Roll(roll::Part::Grid)), |_| Some(Tab(Page::Notes))],
        done: |a, c| a.tour_count().notes > c.notes,
    },
    Step {
        id: "tour.device",
        begin: |a| {
            arrange(a)?;
            a.focus_panel();
            if a.now.session.tracks.is_empty() {
                return a.action(Tab(Page::Devices));
            }
            a.open_device(a.sound_at().0)?;
            a.show_control(Sheet::Sound, "Chain", "Add or remove")
                .map(|_| ())
        },
        at: &[
            |a| control(a, Sheet::Sound, "Chain", "Add or remove"),
            |_| Some(Tab(Page::Devices)),
        ],
        done: |a, c| a.tour_count().devices > c.devices,
    },
    Step {
        id: BROWSER,
        begin: |a| {
            arrange(a)?;
            a.focus_panel();
            a.browser_show(browser::Place::Panel, None)
        },
        at: &[|_| Some(Action::Library(browser::Part::Field))],
        // Something was found and used. That may be a device, and as well an effect
        // for notes, a modulator, another sound of the instrument or a clip.
        done: |a, c| a.now.id > c.number,
    },
    Step {
        id: "tour.launcher",
        begin: |a| {
            arrange(a)?;
            a.focus_panel();
            a.action(Tab(Page::Tools(9)))
        },
        at: &[
            |a| Some(Grid(launch::Part::Cell(a.now.track, 0))),
            |_| Some(Tab(Page::Tools(9))),
        ],
        done: |a, _| a.live.running,
    },
    Step {
        id: "tour.mixer",
        begin: |a| a.layout_show(Shape::Mix),
        at: &[|_| Some(Volume(0)), |_| Some(Strip(mixer::Part::Master))],
        done: |a, c| a.tour_count().levels != c.levels,
    },
    Step {
        id: "tour.recording",
        begin: |a| {
            if a.live.running {
                // What an earlier step had launched keeps a recording away.
                a.pause()?;
            }
            arrange(a)?;
            a.focus_panel();
            a.action(Tab(Page::Tools(1)))
        },
        at: &[|_| Some(Record), |_| Some(Stop)],
        done: |a, _| a.capturing(),
    },
    Step {
        id: "tour.saving",
        begin: arrange,
        at: &[|_| Some(Save)],
        done: |a, _| a.file.is_some() && !a.dirty(),
    },
    Step {
        id: "tour.palette",
        begin: arrange,
        at: &[|_| command("help.palette")],
        done: |a, _| a.desk.palette.is_some(),
    },
    Step {
        id: "tour.help",
        begin: arrange,
        at: &[|_| None],
        done: |a, _| a.desk.help.panel.is_some(),
    },
];
/// How many steps there are, with the offer.
pub fn count() -> usize {
    STEPS.len()
}
/// Topics of the steps, for the test that finds texts left over.
#[cfg(test)]
pub fn topics() -> impl Iterator<Item = &'static str> {
    STEPS.iter().map(|s| s.id)
}

pub struct Tour {
    pub at: usize,
    before: Count,
    /// When the user had done it. The next step comes a moment later.
    done: Option<Instant>,
    /// It cannot open its page now, and says why.
    pub note: String,
}
impl Tour {
    pub fn offer() -> Self {
        Self {
            at: 0,
            before: Count::default(),
            done: None,
            note: String::new(),
        }
    }
    pub fn id(&self) -> &'static str {
        STEPS[self.at].id
    }
    pub fn is_done(&self) -> bool {
        self.done.is_some()
    }
    /// The word that says so.
    pub fn done_word(&self) -> &'static str {
        match self.at + 1 == STEPS.len() {
            true => "done-last",
            false => "done",
        }
    }
    /// It is about the whole browser, and its results have to stay in sight.
    pub fn browses(&self) -> bool {
        self.id() == BROWSER
    }
}
/// Time to see that it worked.
const PAUSE: Duration = Duration::from_millis(1200);

impl Studio {
    fn tour_count(&self) -> Count {
        let tracks = &self.now.session.tracks;
        let lanes = || tracks.iter().map(|t| &t.lane);
        let notes = |l: &session::Lane| {
            let own = l.sequence.as_ref().map_or(0, |s| s.notes.len());
            own + l.notes.len()
        };
        Count {
            tracks: tracks.len(),
            devices: lanes().map(|l| l.sound.len() + l.chain.len()).sum(),
            notes: lanes().map(notes).sum(),
            levels: tracks.iter().map(|t| t.lane.volume).sum::<f64>()
                + self.now.session.master as f64,
            number: self.now.id,
        }
    }
    pub(in crate::studio) fn tour_start(&mut self) -> Result<()> {
        self.release()?;
        self.desk.help.manual = None;
        (self.desk.palette, self.desk.choices) = (None, None);
        self.desk.editor = None;
        self.desk.help.tour = Some(Tour::offer());
        Ok(())
    }
    pub(in crate::studio) fn tour_step(&mut self, d: i32) -> Result<()> {
        let Some(t) = &self.desk.help.tour else {
            return Ok(());
        };
        let from = t.id();
        let to = t.at as i32 + d;
        self.browser_make_way()?;
        if to >= STEPS.len() as i32 {
            return self.tour_leave();
        }
        let at = to.max(0) as usize;
        // What the last step has opened may lie over the next one.
        if d != 0 {
            (self.desk.palette, self.desk.choices) = (None, None);
            if from == BROWSER && self.browser.shown.is_some() {
                self.browser_close()?;
            }
            if at + 1 == STEPS.len() {
                self.desk.help.panel = None;
            }
        }
        let note = match (STEPS[at].begin)(self) {
            Ok(()) => String::new(),
            // It still tells what it is about.
            Err(e) => format!("{e:#}"),
        };
        self.refresh_tools(self.desk.height);
        self.desk.help.tour = Some(Tour {
            at,
            before: self.tour_count(),
            done: None,
            note,
        });
        Ok(())
    }
    pub(in crate::studio) fn tour_leave(&mut self) -> Result<()> {
        if self.desk.help.tour.take().is_some() {
            if self.layout.mixing() {
                arrange(self)?;
            }
            self.prefer(|s| s.toured = true);
            self.status = "The Help page starts the tour again".into();
        }
        Ok(())
    }
    pub(in crate::studio) fn tour_tick(&mut self) {
        let Some(t) = &self.desk.help.tour else {
            return;
        };
        let step = &STEPS[t.at];
        if t.done.is_none() && (step.done)(self, &t.before) {
            if let Some(t) = &mut self.desk.help.tour {
                t.done = Some(Instant::now());
            }
        }
        let over = |t: &Tour| t.done.is_some_and(|d| d.elapsed() >= PAUSE);
        // A list or a recording that was opened is not taken away.
        let free =
            !self.overlay() && !self.browser_over() && !self.capturing() && self.drag.is_none();
        let last = self
            .desk
            .help
            .tour
            .as_ref()
            .is_some_and(|t| t.at + 1 == STEPS.len());
        if free && !last && self.desk.help.tour.as_ref().is_some_and(over) {
            if let Err(e) = self.tour_step(1) {
                self.status = format!("{e:#}");
            }
        }
    }
    /// The topic of the step that is on show.
    #[cfg(test)]
    pub fn tour_at(&self) -> Option<&'static str> {
        self.desk.help.tour.as_ref().map(Tour::id)
    }
    /// As if the pause after a step was over.
    #[cfg(test)]
    pub(in crate::studio) fn tour_hurry(&mut self) {
        let t = self.desk.help.tour.as_mut();
        if let (Some(t), Some(past)) = (t, Instant::now().checked_sub(PAUSE)) {
            t.done = t.done.map(|_| past);
        }
    }
    pub(in crate::studio) fn tour_waits(&self) -> bool {
        let Some(t) = &self.desk.help.tour else {
            return false;
        };
        let free = !self.overlay() && !self.browser_over() && !self.capturing();
        let soon = |d: Instant| d.elapsed() < PAUSE || free;
        t.at + 1 < STEPS.len() && t.done.is_some_and(soon)
    }
    /// What the card points at, among everything on the screen.
    pub fn tour_target(&self, hits: &[Hit]) -> Option<Hit> {
        let t = self.desk.help.tour.as_ref()?;
        let found = |a: Action| hits.iter().rev().find(|h| h.action == a).copied();
        let mut all = STEPS[t.at].at.iter();
        all.find_map(|f| found(f(self)?))
    }
}
