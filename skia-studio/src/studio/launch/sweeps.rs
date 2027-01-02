// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in the slots of the grid: which one has the focus, how it
//! is launched, set, moved and copied, and where the settings are that it moves.
//!
//! A slot of a track holds either music or automation, and the bus of a folder
//! or any other bus has slots that hold automation alone. In lists of what
//! plays, such a clip counts under the number of its row, see `Rail::number`,
//! because the music of the same track goes on beside it.
use super::*;
use audio::automation::{cover::Shown, Owner, Param};
use session::{launcher::Ending, tempo::QUARTER};

pub(super) const TRACK: &str = "A bus has no clips with music. Choose a slot of a track";
pub(in crate::studio) const TAKEN: &str = "This slot has a clip with music. Choose an empty one";
const NO_BUS: &str = "This folder has no bus. Choose one of its tracks";
pub(super) const WHOLE: &str = "Choose a slot first";

/// The row with the automation of a track, or of a row itself.
pub(super) fn beside(track: usize) -> usize {
    match Rail::numbered(track) {
        Some(_) => track,
        None => Rail::Track(track).number(),
    }
}
/// The row that a number stands for, that of the track for its music.
pub fn rail_of(number: usize) -> Rail {
    Rail::numbered(number).unwrap_or(Rail::Track(number))
}
pub(super) fn follow_of(s: &Session, number: usize) -> u8 {
    match rail_of(number) {
        Rail::Track(i) => s.tracks.get(i).map_or(0, |t| t.lane.follow),
        Rail::Bus(_) => 0,
    }
}
/// What plays from a slot under a number.
pub(super) fn played(s: &Session, number: usize, slot: usize) -> Option<Region> {
    match Rail::numbered(number) {
        Some(rail) => Some(s.sweep(rail, slot)?.clip((s.bpm, s.rate))),
        None => Some(s.tracks.get(number)?.lane.launched(slot)?.into_owned()),
    }
}
/// What its curves move, in a few words.
pub fn about(s: &Session, rail: Rail, sweep: &Sweep) -> String {
    let name = |p: &Param| auto::info(s, rail.owner(), p).map_or("Gone".into(), |i| i.name);
    let mut all = sweep.named();
    match (all.next(), all.count()) {
        (None, _) => "No curves".into(),
        (Some(p), 0) => name(p),
        (Some(p), n) => format!("{} + {n}", name(p)),
    }
}
/// Its length in quarters as text, in bars where these come out even.
fn long(s: &Session, len: u64) -> String {
    let at = s.section(0);
    let frames = Sweep {
        len,
        ..Sweep::new(1)
    };
    span_text(frames.frames((at.bpm, at.rate)), at.bpm, at.measure())
}

/// A setting that automation clips move, or have left somewhere.
pub(super) struct Left {
    shown: Shown,
    /// Where its knob was.
    rest: Option<f32>,
}

impl Live {
    /// Look at whole scenes, or at those of a folder or a bus.
    pub(super) fn look(&mut self, folder: Option<u16>, bus: Option<u16>) {
        (self.head, self.folder, self.bus) = (true, folder, bus);
    }
    /// Whole scenes have the focus, for everything there is.
    pub fn whole(&self) -> bool {
        self.head && self.folder.is_none() && self.bus.is_none()
    }
    /// The number under which a slot of a track does something: that of the row
    /// if it is automation, else that of the track.
    pub fn seat(&self, track: usize, slot: usize) -> usize {
        let row = beside(track);
        let idle = |i: usize| self.seated(i, slot) == Now::Idle;
        match row != track && idle(track) && !idle(row) {
            true => row,
            false => track,
        }
    }
    /// Whether the launcher has the music or the automation of a track.
    pub fn holds(&self, track: usize) -> bool {
        self.owns(track) || self.owns(beside(track))
    }
    /// Whether a transition of either is announced.
    pub fn waits(&self, track: usize) -> bool {
        self.queued(track) || self.queued(beside(track))
    }
    /// Remember what a clip does to the settings of its row.
    pub(super) fn leave_to(&mut self, e: &Launch) {
        let Some(rail) = Rail::numbered(e.track) else {
            return;
        };
        self.leave_by(rail, e.frame, |shown, lane| shown.launch(e, lane));
    }
    /// The automation clip that plays in a row has other curves from now on.
    pub(super) fn leave_with(
        &mut self,
        rail: Rail,
        from: u64,
        clip: &std::sync::Arc<session::Clip>,
        motion: Motion,
        began: (u64, u64),
    ) {
        self.leave_by(rail, from, |shown, lane| shown.renew(from, clip, motion, began, lane));
    }
    fn leave_by(&mut self, rail: Rail, from: u64, mut turn: impl FnMut(&mut Shown, f32)) {
        let Some(s) = &self.base else { return };
        let owner = rail.owner();
        let all = session::launcher::sweeps::curves(s.sweeps(rail));
        for c in all.filter(|c| !c.points.is_empty()) {
            let known = |l: &Left| l.shown.owner == owner && l.shown.param == c.param;
            if !self.left_at.iter().any(known) {
                self.left_at.push(Left {
                    shown: Shown::new(owner, c.param.clone(), s.play.throws()),
                    rest: auto::read(s, owner, &c.param),
                });
            }
        }
        let at = self.ground.timeline(from);
        let seed = s.play.throws();
        for l in self.left_at.iter_mut().filter(|l| l.shown.owner == owner) {
            l.shown.reseed(seed);
            let lane = envelope::stands(s, owner, &l.shown.param, at);
            turn(&mut l.shown, lane.unwrap_or(0.));
        }
    }
    /// Where an automation clip has a setting now, or has left it.
    pub(in crate::studio) fn covered(&self, owner: Owner, param: &Param) -> Option<f32> {
        let mut all = self.left_at.iter();
        let mine = all.find(|l| l.shown.owner == owner && l.shown.param == *param)?;
        mine.shown.at(self.now)
    }
    /// Which slot has a setting now, in a word for the lanes: `Slot 3`, or
    /// `Slot` alone where a clip has left it and plays no more.
    pub fn covered_by(&self, owner: Owner, param: &Param) -> Option<String> {
        self.covered(owner, param)?;
        let rail = Rail::of(owner);
        let plays = self.sounding(rail.number());
        let sweeps = self.base.as_ref().map(|s| s.sweeps(rail));
        let moves = |j: &usize| {
            let clip = sweeps.and_then(|all| all.get(*j)?.as_ref());
            clip.is_some_and(|x| x.curves.iter().any(|c| c.param == *param))
        };
        Some(match plays.filter(moves) {
            Some(j) => format!("Slot {}", j + 1),
            None => "Slot".into(),
        })
    }
    /// The settings of an owner that they have now.
    pub(in crate::studio) fn all_covered(&self, owner: Owner) -> Vec<(Param, f32)> {
        let all = self.left_at.iter().filter(|l| l.shown.owner == owner);
        all.filter_map(|l| Some((l.shown.param.clone(), l.shown.at(self.now)?)))
            .collect()
    }
}

impl Studio {
    /// A value that only stays where a clip left it is over once a hand or the
    /// knob has moved it.
    pub(in crate::studio) fn left_on(&mut self) {
        if self.live.left_at.is_empty() {
            return;
        }
        let now = self.live.now;
        let mut all = std::mem::take(&mut self.live.left_at);
        let seed = self.live.base.as_ref().map(|s| s.play.throws());
        for l in &mut all {
            if let Some(seed) = seed {
                // As the engine has it.
                l.shown.reseed(seed);
            }
            let (owner, param) = (l.shown.owner, &l.shown.param);
            let rest = auto::read(&self.now.session, owner, param);
            if self.hand_on(owner, param).is_some() || rest != l.rest {
                l.rest = rest;
                l.shown.let_go(now);
            }
        }
        self.live.left_at = all;
    }

    // -------------------------------------------------------------- focus

    /// The row whose automation belongs to the slot with the focus: that of
    /// the track, of the bus, or of the folder's bus. None for whole scenes.
    pub(in crate::studio) fn grid_rail(&self) -> Option<Rail> {
        let live = &self.live;
        match (live.head, live.folder, live.bus) {
            (false, ..) => Some(Rail::Track(self.now.track)),
            (true, Some(id), _) => self.group_bus(id).map(Rail::Bus),
            (true, None, bus) => bus.map(Rail::Bus),
        }
    }
    /// The slot with the focus, if automation lies in it.
    pub(in crate::studio) fn sweep_here(&self) -> Option<(Rail, usize)> {
        let (rail, j) = (self.grid_rail()?, self.live.slot);
        self.now.session.sweep(rail, j).map(|_| (rail, j))
    }
    pub(in crate::studio) fn sweep_shown(&self) -> Option<(Rail, &Sweep)> {
        let (rail, j) = self.sweep_here()?;
        Some((rail, self.now.session.sweep(rail, j)?))
    }
    /// Why no automation can lie in the slot with the focus.
    fn no_rail(&self) -> &'static str {
        match self.live.folder {
            Some(_) => NO_BUS,
            None => WHOLE,
        }
    }
    /// The automation in a slot of a track or row.
    pub(in crate::studio) fn sweep_at(&self, i: usize, j: usize) -> Option<(Rail, &Sweep)> {
        let rail = rail_of(i);
        Some((rail, self.now.session.sweep(rail, j)?))
    }
    /// The number under which what lies in a slot is launched.
    pub(in crate::studio) fn slot_number(&self, i: usize, j: usize) -> usize {
        self.sweep_at(i, j).map_or(i, |(rail, _)| rail.number())
    }
    /// The same for the slot with the focus.
    pub(in crate::studio) fn grid_number(&self) -> usize {
        match self.grid_rail() {
            Some(rail @ Rail::Bus(_)) => rail.number(),
            _ => self.slot_number(self.now.track, self.live.slot),
        }
    }
    /// Launch settings of whatever lies in a slot.
    pub(in crate::studio) fn cue_at(&self, i: usize, j: usize) -> Option<&Cue> {
        if let Some((_, x)) = self.sweep_at(i, j) {
            return Some(x.cue());
        }
        Some(self.now.session.tracks.get(i)?.lane.slot(j)?.cue())
    }
    /// The same for the slot with the focus.
    pub(in crate::studio) fn cue_on(&self) -> Option<&Cue> {
        if self.live.head && self.sweep_here().is_none() {
            return None;
        }
        self.cue_at(self.grid_number(), self.live.slot)
    }
    /// Whether anything lies in a scene.
    pub(super) fn scene_filled(&self, j: usize) -> bool {
        let s = &self.now.session;
        (0..s.tracks.len()).any(|i| !s.slot_free(i, j))
            || s.routing.buses.iter().any(|b| s.sweep(Rail::Bus(b.id), j).is_some())
    }
    pub(in crate::studio) fn rail_name(&self, rail: Rail) -> String {
        let s = &self.now.session;
        let name = match rail {
            Rail::Track(i) => s.tracks.get(i).map(|t| &t.lane.name),
            Rail::Bus(id) => s.routing.bus(id).map(|b| &b.name),
        };
        name.cloned().unwrap_or_default()
    }
    pub(super) fn bus_focus(&mut self, id: u16, slot: usize) {
        self.live.look(None, Some(id));
        (self.live.slot, self.live.chip) = (slot, None);
        self.grid_reveal();
    }
    /// Go to a slot of a row, for a folder's bus to the row of the folder.
    pub(in crate::studio) fn rail_focus(&mut self, rail: Rail, slot: usize) {
        let folders = &self.now.session.folders;
        match rail {
            Rail::Track(i) => self.grid_focus(i, slot),
            Rail::Bus(id) => match folders.iter().find(|f| f.bus == id).map(|f| f.id) {
                Some(folder) => self.group_focus(folder, slot),
                None => self.bus_focus(id, slot),
            },
        }
    }
    /// The row above or below that can hold automation.
    pub(super) fn rail_beside(&self, rail: Rail, d: i32) -> Option<Rail> {
        let s = &self.now.session;
        let rows = self.grid_rows().into_iter();
        let all: Vec<Rail> = rows
            .filter_map(|row| match row {
                groups::Row::Track(i) => Some(Rail::Track(i)),
                groups::Row::Folder(k) => self.group_bus(s.folders[k].id).map(Rail::Bus),
                groups::Row::Bus(id) => Some(Rail::Bus(id)),
            })
            .collect();
        let at = all.iter().position(|r| *r == rail)? as i64 + d as i64;
        usize::try_from(at).ok().and_then(|at| all.get(at).copied())
    }

    // ------------------------------------------------------- what they do

    /// A click on something in the row of a bus. None if it is about something
    /// else.
    pub(super) fn rail_do(&mut self, part: Part) -> Option<Result<()>> {
        let id = match part {
            Part::Rail(id, _) | Part::RailLabel(id) | Part::RailStop(id) | Part::RailBack(id) => id,
            _ => return None,
        };
        let s = &self.now.session;
        let row = Rail::Bus(id);
        if s.routing.bus(id).is_none() {
            return Some(Ok(()));
        }
        Some(match part {
            Part::Rail(_, j) if j < s.scene_count() => {
                let filled = s.sweep(row, j).is_some();
                self.bus_focus(id, j);
                match filled {
                    true => self.slot_press(row.number(), j, true),
                    false => {
                        self.grid_say();
                        Ok(())
                    }
                }
            }
            Part::RailLabel(_) => {
                self.bus_focus(id, self.live.slot);
                self.grid_say();
                Ok(())
            }
            Part::RailStop(_) => self.halt(Some(row.number())),
            Part::RailBack(_) => self.launch(Some(row.number()), None),
            _ => Ok(()),
        })
    }
    /// Launch the slot of a bus that has the focus. It cannot record.
    pub(super) fn bus_act(&mut self) -> Result<()> {
        let (i, j) = (self.grid_number(), self.live.slot);
        ensure!(self.sweep_here().is_some(), "This slot is empty");
        self.slot_press(i, j, true)
    }
    pub(super) fn bus_say(&self) -> String {
        let j = self.live.slot;
        let Some(rail) = self.grid_rail() else {
            return String::new();
        };
        let name = self.rail_name(rail);
        let s = &self.now.session;
        let what = match (self.live.state(rail.number(), j), s.sweep(rail, j)) {
            (_, None) => "empty".into(),
            (Now::Idle, Some(x)) => format!("automation, {}", about(s, rail, x)),
            (now, Some(_)) => format!("automation, {now:?}").to_lowercase(),
        };
        format!("{name}, scene {}: {what}", j + 1)
    }
    /// Show the curves of the automation clip with the focus. An empty slot
    /// gets a new one, four bars long.
    pub(in crate::studio) fn sweep_open(&mut self) -> Result<()> {
        if let Some(why) = self.sweep_refusal() {
            anyhow::bail!(why);
        }
        let (rail, j) = (self.grid_rail().context(WHOLE)?, self.live.slot);
        if self.sweep_here().is_none() {
            let bar = self.now.session.section(0).measure();
            let mut new = Sweep::new((4. * bar).round().max(1.) as u64);
            if self.names_clips() {
                self.now.session.name_sweep(rail, &mut new);
            }
            self.grid_change("Automation clip added", |s| s.put_sweep(rail, j, Some(new)))?;
        }
        self.curve_of_slot(rail, j)
    }
    /// Why there is none to show, and none can be made.
    pub(in crate::studio) fn sweep_refusal(&self) -> Option<&'static str> {
        let j = self.live.slot;
        match self.grid_rail() {
            None => Some(self.no_rail()),
            Some(Rail::Track(i)) => {
                let t = self.now.session.tracks.get(i);
                t.is_some_and(|t| t.lane.slot(j).is_some()).then_some(TAKEN)
            }
            Some(Rail::Bus(_)) => None,
        }
    }

    /// Launch the automation of a folder without its tracks.
    pub(in crate::studio) fn sweep_alone(&mut self) -> Result<()> {
        if let Some(why) = self.alone_refusal() {
            anyhow::bail!(why);
        }
        self.sweep_knob(Knob::Alone, 1, 1)
    }
    pub(in crate::studio) fn alone_refusal(&self) -> Option<&'static str> {
        match self.live.head && self.live.folder.is_some() {
            false => Some("Choose a scene of a folder first"),
            true if self.sweep_here().is_none() => Some("This scene of the folder has no automation"),
            true => None,
        }
    }

    /// Automation in an empty slot of the first track, in the first one of a
    /// new bus, and in the third scene of a new folder.
    #[cfg(test)]
    pub(in crate::studio) fn slots_with_automation(&mut self) -> Result<()> {
        let point = |at, v| auto::Point::new(at, v, auto::Shape::Linear);
        let mut x = Sweep::new(8);
        x.set_cue(|c| c.name = "Rise".into());
        x.curves = vec![auto::Curve {
            param: Param::Volume,
            label: String::new(),
            points: vec![point(0, 0.2), point(5 * QUARTER, 0.8)],
        }];
        let s = &mut self.now.session;
        let echo = s.routing.add("Echo")?;
        let (folder, _) = s.fold_tracks(&[0], "Group")?;
        let j = (0..s.scene_count()).find(|j| s.slot_free(0, *j));
        let j = j.context("no room")?;
        let bus = s.folder(folder).map_or(0, |f| f.bus);
        s.put_sweep(Rail::Track(0), j, Some(x.clone()))?;
        s.put_sweep(Rail::Bus(bus), 2, Some(x.clone()))?;
        s.put_sweep(Rail::Bus(echo), 0, Some(x))?;
        self.arrange_refresh();
        self.grid_tidy();
        self.rail_focus(Rail::Bus(echo), 0);
        Ok(())
    }

    // ------------------------------------------------------------- editing

    pub(super) fn sweep_copy(&mut self) -> Result<()> {
        let (rail, x) = self.sweep_shown().context("This slot is empty")?;
        let (name, x) = (self.rail_name(rail), x.clone());
        self.live.clipboard = Some(Clipboard::Sweep(Box::new(x)));
        self.status = format!("Automation of {name} copied");
        Ok(())
    }
    pub(super) fn sweep_paste(&mut self, x: &Sweep) -> Result<()> {
        let rail = self.grid_rail().context(self.no_rail())?;
        let j = self.live.slot;
        let left = x.curves.len();
        let x = self.now.session.fit_sweep(rail, x)?;
        let left = left - x.curves.len();
        self.grid_change("Automation pasted", |s| s.put_sweep(rail, j, Some(x)))?;
        if left > 0 {
            let curves = arrange::count(left, "automation curve");
            self.status = format!("Automation pasted without {curves} for settings not here");
        }
        Ok(())
    }
    /// Put the automation of a copied scene into another. Curves for settings
    /// that are not there are left out, and so are rows that are gone.
    pub(super) fn sweeps_paste(s: &mut Session, all: &[(Rail, Sweep)], slot: usize) -> Result<()> {
        for (rail, x) in all {
            let there = s.rails().any(|r| r == *rail);
            let free = !matches!(rail, Rail::Track(i) if !s.slot_free(*i, slot));
            if !there || !free {
                continue;
            }
            if let Ok(x) = s.fit_sweep(*rail, x) {
                s.put_sweep(*rail, slot, Some(x))?;
            }
        }
        Ok(())
    }
    pub(super) fn sweep_duplicate(&mut self, rail: Rail, j: usize) -> Result<()> {
        let s = &self.now.session;
        let x = s.sweep(rail, j).context("This slot is empty")?.clone();
        let count = s.scene_count();
        let free = |k: &usize| match rail {
            Rail::Track(i) => s.slot_free(i, *k),
            rail => s.sweep(rail, *k).is_none(),
        };
        let to = (j + 1..count).find(free).unwrap_or(count);
        self.grid_change("Slot duplicated", |s| {
            if to == count {
                s.insert_scene(count)?;
            }
            s.put_sweep(rail, to, Some(x))
        })?;
        self.grid_scene(to);
        Ok(())
    }
    /// Move or copy automation. What lies in the other slot of the same row
    /// changes places with it.
    pub(super) fn sweep_move(
        &mut self,
        from: (Rail, usize),
        to: (Rail, usize),
        copy: bool,
    ) -> Result<()> {
        if from == to {
            return Ok(());
        }
        let s = &self.now.session;
        let x = s.sweep(from.0, from.1).context("This slot is empty")?;
        let same = from.0 == to.0;
        let x = match same {
            true => x.clone(),
            false => s.fit_sweep(to.0, x)?,
        };
        let back = s.sweep(to.0, to.1).filter(|_| same).cloned();
        let music = match to.0 {
            Rail::Track(i) if same => {
                let t = &s.tracks[i];
                t.lane.slot(to.1).map(|c| (i, t.clone(), c.clone()))
            }
            _ => None,
        };
        let status = match (copy, back.is_some() || music.is_some()) {
            (true, _) => "Slot copied",
            (_, true) => "Slots exchanged",
            _ => "Slot moved",
        };
        self.grid_change(status, |s| {
            s.put_sweep(to.0, to.1, Some(x))?;
            match music.filter(|_| !copy) {
                Some((i, t, c)) => s.bring_slot(&t, &c, i, from.1, true),
                None if copy => Ok(()),
                None => s.put_sweep(from.0, from.1, back),
            }
        })?;
        self.rail_focus(to.0, to.1);
        Ok(())
    }
    /// Write one pass of an automation clip into the lanes of its row.
    pub(super) fn sweep_arrange(&mut self, rail: Rail, j: usize, at: u64) -> Result<()> {
        ensure!(
            !self.live.running,
            "Stop the performance before changing the arrangement"
        );
        let mut end = at;
        self.grid_change("Automation written into the lanes", |s| {
            end = s.arrange_sweep(rail, j, at)?;
            Ok(())
        })?;
        self.arrange_refresh();
        self.cursor = end.min(self.now.session.end());
        Ok(())
    }

    // ------------------------------------------------------------ settings

    /// The settings that only automation clips have.
    pub(super) fn sweep_chips(&self) -> Vec<(Knob, &'static str, String, bool)> {
        let Some((_, x)) = self.sweep_shown() else {
            return vec![];
        };
        let curves = match x.curves.len() {
            0 => "None".into(),
            n => n.to_string(),
        };
        let mut out = vec![
            (Knob::Ending, "At the end", x.end.name().into(), x.end != Ending::Lane),
            (Knob::Curves, "Curves", curves, false),
        ];
        if self.live.folder.is_some() {
            out.push((Knob::Alone, "Launch", "Automation".into(), false));
        }
        out
    }
    /// Lengths and places are kept in parts of a quarter, whatever the tempo.
    pub(super) fn sweep_knob(&mut self, knob: Knob, d: i32, steps: i32) -> Result<()> {
        const STEP: u64 = QUARTER / 4;
        let (rail, j) = self.sweep_here().context("This slot is empty")?;
        let step = |x: u64| {
            let n = ((x + STEP / 2) / STEP) as i64 + i64::from(steps);
            n.max(0) as u64 * STEP
        };
        let status = match knob {
            Knob::Alone => {
                let row = rail.number();
                return self.slot_press(row, j, true);
            }
            Knob::Curves => return self.curve_of_slot(rail, j),
            Knob::Ending => "What follows an automation clip changed",
            Knob::Length => "Clip length changed",
            _ => "Clip loop changed",
        };
        let mut end = self.now.session.sweep(rail, j).map_or(Default::default(), |x| x.end);
        if knob == Knob::Ending {
            end = choices::turn(&Ending::ALL, &end, d, |e| e.name())?;
        }
        self.grid_change(status, |s| {
            s.edit_sweep(rail, j, |x| {
                let (len, (a, b)) = (x.len, x.loop_range());
                let least = STEP.min(len);
                match knob {
                    Knob::Ending => x.end = end,
                    Knob::Length => {
                        x.len = step(len).clamp(STEP, session::launcher::sweeps::LONGEST);
                    }
                    Knob::LoopFrom => x.set_cue(|c| {
                        // The loop keeps its length while there is room.
                        c.loop_start = step(a).min(len - least);
                        let rest = len - c.loop_start;
                        c.loop_len = if b - a >= rest { 0 } else { b - a };
                    }),
                    Knob::LoopFor => x.set_cue(|c| {
                        let new = step(b - a).clamp(least, len - a);
                        c.loop_len = if a + new >= len { 0 } else { new };
                    }),
                    _ => x.set_cue(|c| {
                        let end = if c.looped { b } else { len };
                        c.entry = step(c.entry).min(end.saturating_sub(least));
                    }),
                }
            })
        })
    }
    /// The places of an automation clip as text: its length, the start and
    /// length of its loop, and where a launch starts to play.
    pub(super) fn sweep_spans(&self, x: &Sweep) -> [String; 4] {
        let (a, b) = x.loop_range();
        [x.len, a, b - a, x.cue().entry].map(|len| long(&self.now.session, len))
    }
}
