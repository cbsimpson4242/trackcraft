// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools in the arrangement: time over tracks, clips and fades from the
//! pencil, cuts through several tracks, and the eraser.
use super::super::tools::{Stroke as Any, Tool};
use super::*;

/// A knife, an eraser or a fade on its way.
pub struct Stroke {
    pub tool: Tool,
    pub second: bool,
    /// Frames where it began and where it is, on the grid, and the rows.
    pub from: (u64, usize),
    pub to: (u64, usize),
    /// Clips that go, or that are cut.
    pub hit: Picked,
    last: (f32, f32),
    fade: Option<(usize, usize, bool, Revision)>,
}
type Picked = Vec<(usize, usize)>;

impl Arrange {
    /// Something is held that a tool or the pointer began here.
    pub(in crate::studio) fn dragging(&self) -> bool {
        self.held.is_some() || self.pull.is_some()
    }
    pub(in crate::studio) fn marking(&self) -> bool {
        matches!(self.grab(), Some(Grab::Range { .. }))
    }
}

impl Studio {
    /// A range is being marked, which edges of clips and events hold as well.
    pub(in crate::studio) fn hands_mark_time(&self) -> bool {
        use super::super::strands::How;
        let lane = matches!(
            self.arrange.strands.how(),
            Some(How::Mark(_) | How::MarkAll(_))
        );
        self.hands.marking || self.arrange.marking() || lane
    }
    pub(in crate::studio) fn lanes_tool(
        &mut self,
        hit: Hit,
        tool: Tool,
        second: bool,
        x: f32,
        y: f32,
    ) -> Result<()> {
        self.inspector.focus = false;
        self.arrange.focus = true;
        self.arrange.lanes_of.focus = false;
        self.arrange.strands.focus = false;
        self.midi.sheet.slot = None;
        let within = match hit.action {
            Action::Event(events::Part::Clip(i, j)) => self.events.focus.then_some((i, j)),
            _ => None,
        };
        let within = within.filter(|c| *c == (self.now.track, self.now.clip));
        if within.is_some() && matches!(tool, Tool::Pencil | Tool::Knife | Tool::Eraser) {
            return self.events_tool(hit, tool, second, x, y);
        }
        self.events.focus = false;
        if tool != Tool::Time {
            self.editable()?;
        }
        let spot = self.spot(x, y);
        let row = self.arrange.row_at(spot.1);
        match tool {
            Tool::Pointer => {}
            Tool::Time => {
                self.hands.marking = true;
                let at = self.at(x);
                let far = self.arrange.range.filter(|_| self.midi.roll.mods.shift);
                let from = far.map(|(a, b)| match at.abs_diff(a) < at.abs_diff(b) {
                    true => b,
                    false => a,
                });
                if from.is_none() {
                    self.pick_none();
                }
                self.arrange.on = On::Time;
                self.arrange_hold(Action::Arrange(Part::Field), x, y);
                let grab = Grab::Range {
                    from: from.unwrap_or(at),
                    row: row.filter(|_| !second && from.is_none()),
                };
                if let Some(h) = &mut self.arrange.held {
                    h.grab = grab;
                }
                if from.is_some() {
                    self.arrange_move(x, y);
                }
            }
            // These two have files of their own.
            Tool::Audition | Tool::Spray => {}
            Tool::Pencil => return self.lanes_pencil(hit, row, x, y),
            Tool::Knife | Tool::Eraser => {
                let row = row.context("There is no track here")?;
                let at = (self.at(x), row);
                let mut stroke = Stroke {
                    tool,
                    second,
                    from: at,
                    to: at,
                    hit: vec![],
                    last: (x, y),
                    fade: None,
                };
                self.lanes_stroke(&mut stroke, x, y);
                self.hands.stroke = Some(Any::Lanes(stroke));
            }
        }
        Ok(())
    }
    fn lanes_pencil(&mut self, hit: Hit, row: Option<usize>, x: f32, y: f32) -> Result<()> {
        let clip = match hit.action {
            Clip(i, j) | Left(i, j) | Right(i, j) | FadeIn(i, j) | FadeOut(i, j) => Some((i, j)),
            Action::Event(events::Part::Clip(i, j)) => Some((i, j)),
            _ => None,
        };
        let track = clip
            .map(|c| c.0)
            .or_else(|| match self.arrange.rows.get(row?)?.row {
                Row::Track(i) => Some(i),
                Row::Folder(_) => None,
            });
        let track = track.context("Draw on the row of a track")?;
        let t = self
            .now
            .session
            .tracks
            .get(track)
            .context("Choose a track")?;
        // On audio it draws fades, everywhere else clips of notes.
        let audio = clip.filter(|c| t.sound_at(c.1));
        let Some((i, j)) = audio else {
            let row = row.context("Draw on the row of a track")?;
            // A new clip may lie behind the end of the song.
            let at = self.grid(self.spot(x, y).0);
            self.arrange_hold(Action::Arrange(Part::Field), x, y);
            if let Some(h) = &mut self.arrange.held {
                h.grab = Grab::Draw {
                    from: at,
                    to: at,
                    row,
                };
            }
            self.hands.drawing = Some((track, clip));
            return Ok(());
        };
        let c = t.lane.clips.get(j).context("Select a clip")?;
        let at = self.spot(x, y).0;
        let rising = at < c.start as f64 + c.len as f64 / 2.;
        self.pick_clips(vec![(i, j)]);
        (self.now.track, self.now.clip) = (i, j);
        self.hands.stroke = Some(Any::Lanes(Stroke {
            tool: Tool::Pencil,
            second: false,
            from: (at as u64, row.unwrap_or(0)),
            to: (at as u64, row.unwrap_or(0)),
            hit: vec![],
            last: (x, y),
            fade: Some((i, j, rising, self.now.clone())),
        }));
        Ok(())
    }
    /// Tracks that a stroke went over.
    fn lanes_under(&self, s: &Stroke) -> Vec<usize> {
        self.tracks_between(s.from.1, s.to.1)
    }
    /// The clip that is seen at a frame of a track.
    pub(in crate::studio) fn clip_seen(&self, i: usize, at: u64) -> Option<usize> {
        let clips = &self.now.session.tracks.get(i)?.lane.clips;
        clips
            .iter()
            .rposition(|c| !c.is_blank() && c.start <= at && at < c.end())
    }
    /// Frames where a knife cuts.
    pub(in crate::studio) fn lanes_cuts(&self, s: &Stroke) -> Vec<u64> {
        let (a, b) = (s.from.0.min(s.to.0), s.from.0.max(s.to.0));
        if !s.second || a == b {
            return vec![s.to.0];
        }
        let step = self.snap_step();
        self.now
            .session
            .step_lines((a.saturating_sub(1), b + 1), step)
    }
    /// The time that goes where only a part is erased.
    pub fn lanes_part(&self, s: &Stroke) -> (u64, u64) {
        let (a, b) = (s.from.0.min(s.to.0), s.from.0.max(s.to.0));
        match a == b {
            true => self.cell_at(a),
            false => (a, b),
        }
    }
    /// One step of the grid.
    pub(in crate::studio) fn cell_at(&self, at: u64) -> (u64, u64) {
        let (session, step) = (&self.now.session, self.snap_step());
        let next = session.step_beside(at, step, true);
        (session.step_beside(next, step, false).min(at), next)
    }
    pub(in crate::studio) fn lanes_stroke(&mut self, s: &mut Stroke, x: f32, y: f32) {
        let last = self.arrange.rows.len().saturating_sub(1);
        let row = |a: &Self, y: f32| match a.spot(x, y).1 {
            h if h < 0. => 0,
            h => a.arrange.row_at(h).unwrap_or(last),
        };
        if let Some((i, j, rising, base)) = &s.fade {
            let c = &base.session.tracks[*i].lane.clips[*j];
            let at = self.at(x).clamp(c.start, c.end());
            let len = if *rising { at - c.start } else { c.end() - at };
            let mut next = c.clone();
            super::super::edit::set_fade(&mut next, *rising, len);
            self.now.session.tracks[*i].lane.clips[*j] = next;
            let side = if *rising { "in" } else { "out" };
            self.status = said!("Fade {side} {what} ms", side, what = len * 1000 / RATE as u64);
            return;
        }
        s.to = (self.at(x), row(self, y));
        if s.tool == Tool::Eraser && !s.second {
            // Whatever lies between two places of a fast pointer counts.
            let (dx, dy) = (x - s.last.0, y - s.last.1);
            let count = (dx.hypot(dy) / 3.).ceil().clamp(1., 400.);
            for k in 0..=count as i32 {
                let t = k as f32 / count;
                let (px, py) = (s.last.0 + dx * t, s.last.1 + dy * t);
                let r = row(self, py);
                let at = self.spot(px, py).0 as u64;
                for i in self.tracks_between(r, r) {
                    if let Some(j) = self.clip_seen(i, at) {
                        if !s.hit.contains(&(i, j)) {
                            s.hit.push((i, j));
                        }
                    }
                }
            }
            s.last = (x, y);
            self.status = match s.hit.len() {
                0 => say("Drag over clips to delete them").into(),
                n => said!("{count_of} to delete", count_of = count_of(n)),
            };
            return;
        }
        let tracks = self.lanes_under(s);
        s.last = (x, y);
        if s.tool == Tool::Knife {
            let cuts = self.lanes_cuts(s);
            let own = cuts
                .iter()
                .flat_map(|at| self.now.session.sounding(&tracks, *at));
            s.hit = own.collect();
            let cut = s.hit.len();
            s.hit.sort_unstable();
            s.hit.dedup();
            self.status = said!("{count} on {count2}", count = count(cut, "cut"), count2 = count(tracks.len(), "track"));
        } else {
            s.hit = self.clips_within(self.lanes_part(s), |i| tracks.contains(&i));
            self.status = said!("Part of {count_of} to delete", count_of = count_of(s.hit.len()));
        }
    }
    pub(in crate::studio) fn lanes_done(&mut self, s: Stroke) -> Result<()> {
        if let Some((i, j, _, base)) = s.fade {
            let clip = |r: &Revision| r.session.tracks[i].lane.clips[j].clone();
            if clip(&self.now) != clip(&base) {
                let status = std::mem::take(&mut self.status);
                self.commit(base);
                self.rebuild()?;
                self.status = said!("{status}   •   Ctrl+Z to undo", status);
            }
            return Ok(());
        }
        let tracks = self.lanes_under(&s);
        if s.tool == Tool::Knife {
            return self.tool_cut(&tracks, &self.lanes_cuts(&s));
        }
        if s.second {
            return self.tool_rub(&tracks, self.lanes_part(&s));
        }
        match s.hit.is_empty() {
            true => {
                self.status = say("Nothing to erase here").into();
                Ok(())
            }
            false => self.lanes_erase(s.hit),
        }
    }
    pub(in crate::studio) fn tool_cut(&mut self, tracks: &[usize], times: &[u64]) -> Result<()> {
        let mut cut = 0;
        let label = match times.len() {
            1 => "Split clips",
            _ => "Split clips at grid lines",
        };
        let parts = self.arrange_change(label, |s| {
            let (parts, n) = s.cut_tracks(tracks, times)?;
            ensure!(n > 0, "Nothing to split here");
            cut = n;
            Ok(parts)
        })?;
        self.pick_clips(parts);
        self.status = said!("{count}   •   Ctrl+Z to undo", count = count(cut, "cut"));
        Ok(())
    }
    /// The same edit as the delete key, for these clips.
    fn lanes_erase(&mut self, mut clips: Picked) -> Result<()> {
        clips.sort_unstable();
        self.arrange.on = On::Clips;
        self.arrange.folder = None;
        self.arrange.tracks.clear();
        (self.now.track, self.now.clip) = clips[0];
        self.arrange.clips = if clips.len() > 1 { clips } else { vec![] };
        self.arrange_delete("Delete")
    }
    /// Only what lies in some time, on some tracks.
    pub(in crate::studio) fn tool_rub(
        &mut self,
        tracks: &[usize],
        range: (u64, u64),
    ) -> Result<()> {
        self.arrange_change("Delete part of clips", |s| {
            let some = s.clear_range_along(range, Some(tracks))?;
            ensure!(some, "Nothing to erase here");
            Ok(())
        })?;
        self.arrange.clips.clear();
        Ok(())
    }
    /// The end of a gesture of the time tool or of the pencil that the
    /// arrangement holds. False if there is none.
    pub(in crate::studio) fn lanes_let_go(&mut self) -> Result<bool> {
        let Some(h) = self.arrange.held.as_ref() else {
            (self.hands.marking, self.hands.drawing) = (false, None);
            return Ok(false);
        };
        let (grab, from) = (h.grab, h.from);
        if std::mem::take(&mut self.hands.marking) {
            let at = self.at(from.0);
            self.arrange_release()?;
            if self.arrange.range.is_none() {
                self.arrange.on = On::Clips;
                if let (Grab::Range { row: Some(r), .. }, false) = (grab, self.live.running) {
                    let row = self.arrange.rows.get(r).map(|l| l.row);
                    if let Some(Row::Track(i)) = row.filter(|r| *r != Row::Track(self.now.track)) {
                        self.action(Select(i))?;
                    }
                }
                self.locate(at)?;
            }
            return Ok(true);
        }
        if let Some((track, clip)) = self.hands.drawing.take() {
            if let Grab::Draw { from, to, .. } = grab {
                if from != to {
                    return self.arrange_release();
                }
                let spot = self.arrange.held.take().map_or(0., |h| h.spot.0);
                match clip {
                    Some(c) => self.pick_clips(vec![c]),
                    None => self.clip_in_bar(track, spot as u64)?,
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    // --------------------------------------------------------------- keys

    /// Tracks that a tool works on from the keys.
    fn tool_tracks(&self) -> Vec<usize> {
        let a = &self.arrange;
        if a.on == On::Time && a.range.is_some() {
            let all = || (0..self.now.session.tracks.len()).collect();
            return a.lanes.clone().unwrap_or_else(all);
        }
        if a.on == On::Tracks {
            return self.chosen().0;
        }
        let mut all: Vec<usize> = self.picked().iter().map(|c| c.0).collect();
        if all.is_empty() {
            all.push(self.now.track);
        }
        all.dedup();
        all
    }
    pub(in crate::studio) fn arrange_use(&mut self, tool: Tool, second: bool) -> Result<()> {
        self.arrange.focus = true;
        let (at, tracks) = (self.cursor, self.tool_tracks());
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        let seen = |a: &Self| -> Picked {
            let on = |i: &usize| Some((*i, a.clip_seen(*i, at)?));
            tracks.iter().filter_map(on).collect()
        };
        match tool {
            Tool::Pointer => {
                let mut clips = seen(self);
                ensure!(!clips.is_empty(), "No clip at the playhead on this track");
                if second {
                    clips.extend(self.arrange.clips.iter().copied());
                }
                self.arrange.on = On::Clips;
                self.arrange.tracks.clear();
                self.status = said!("{count} selected", count = count(clips.len(), "clip"));
                self.pick_clips(clips);
                Ok(())
            }
            Tool::Time => {
                let Some(from) = self.hands.began.take().filter(|f| *f != at) else {
                    self.hands.began = Some(at);
                    self.status =
                        say("Marking begins here   •   Move the playhead and use the tool again").into();
                    return Ok(());
                };
                self.arrange.range = Some((from.min(at), from.max(at)));
                self.arrange.mark_on((!second).then_some(tracks));
                self.arrange.on = On::Time;
                self.say_range();
                Ok(())
            }
            Tool::Audition | Tool::Spray => Ok(()),
            Tool::Pencil if second => self.arrange_use(Tool::Eraser, false),
            Tool::Pencil => {
                // A fade from the nearer end up to the playhead on audio, and a
                // clip of notes everywhere else.
                let on = seen(self);
                let audio = |c: &&(usize, usize)| self.now.session.tracks[c.0].sound_at(c.1);
                let Some(&(i, j)) = on.iter().find(audio) else {
                    return self.clip_do(clips::Key::Draw);
                };
                self.arrange_change("Draw fade", |s| {
                    let c = &mut s.tracks[i].lane.clips[j];
                    let rising = at - c.start < c.end() - at;
                    let len = if rising { at - c.start } else { c.end() - at };
                    super::super::edit::set_fade(c, rising, len);
                    Ok(())
                })
            }
            Tool::Knife if !second => match (self.arrange.on, self.arrange.range) {
                (On::Time, Some((a, b))) => self.tool_cut(&tracks, &[a, b]),
                _ => self.tool_cut(&tracks, &[at]),
            },
            Tool::Knife => {
                let marked = self.arrange.range.filter(|_| self.arrange.on == On::Time);
                let range = marked.or_else(|| self.now.session.clip_span(&seen(self)));
                let range = range.context("Mark some time, or put the playhead in a clip")?;
                let lines = self.now.session.step_lines(range, self.snap_step());
                self.tool_cut(&tracks, &lines)
            }
            Tool::Eraser if !second => {
                let clips = seen(self);
                ensure!(!clips.is_empty(), "No clip at the playhead on this track");
                self.lanes_erase(clips)
            }
            Tool::Eraser => {
                let marked = self.arrange.range.filter(|_| self.arrange.on == On::Time);
                let range = marked.unwrap_or_else(|| self.cell_at(at));
                self.tool_rub(&tracks, range)
            }
        }
    }
    /// Put back what was there before a stroke.
    pub(in crate::studio) fn lanes_undone(&mut self, s: Stroke) {
        if let Some((.., base)) = s.fade {
            self.now = base;
        }
    }
    /// What the drawing shows of a stroke.
    pub fn lanes_shown(&self) -> Option<&Stroke> {
        match &self.hands.stroke {
            Some(Any::Lanes(s)) if s.fade.is_none() => Some(s),
            _ => None,
        }
    }
    /// Where a knife at a stroke or in wait would cut: frames, and first and
    /// last row.
    pub fn knife_lines(&self) -> Option<(Vec<u64>, usize, usize)> {
        if let Some(s) = self.lanes_shown() {
            let rows = (s.from.1.min(s.to.1), s.from.1.max(s.to.1));
            return (s.tool == Tool::Knife).then(|| (self.lanes_cuts(s), rows.0, rows.1));
        }
        let (Tool::Knife, x, y) = self.tool_mark()? else {
            return None;
        };
        let over = self.tool_at(self.hover?)?.0 == super::super::tools::Editor::Arrange;
        let row = self.arrange.row_at(self.spot(x, y).1).filter(|_| over)?;
        Some((vec![self.at(x)], row, row))
    }
}
fn count_of(n: usize) -> String {
    count(n, "clip")
}
