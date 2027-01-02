// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools in lanes with automation, on a curve over the clips and in the
//! lane of the tempo. What they do to a curve is in `lanes/pointer.rs` and
//! `lanes/edit.rs`. Here is which of them a press gets, and the same from the
//! keys.
use super::*;
use crate::audio::automation::{self as auto, Owner, Param, Point};
use crate::studio::strands::{self as lanes, Key, Part, Place};
use session::ranges::curves::{timed, Time};

const NEAR: &str = "This curve has no points yet";
const NO_TIME: &str = "Mark some time in a lane first";
/// What needs clips cannot be done where only curves are marked.
pub(in crate::studio) const NO_CLIPS: &str = "Only lanes are marked. Mark time on a track as well";

impl Studio {
    /// The tool that works in a lane: that of the gesture, or the one in hand.
    pub(in crate::studio) fn tool_in_lane(&self) -> Tool {
        self.hands.lane.map_or(self.hands.arrange, |l| l.0)
    }
    pub(in crate::studio) fn tool_second(&self) -> bool {
        self.hands.lane.is_some_and(|l| l.1)
    }
    /// The button is up, and the tool in hand is the one that counts again.
    pub(in crate::studio) fn lane_over(&mut self) {
        self.hands.lane = None;
    }
    /// A tool other than the pointer is drawing in a lane.
    pub(super) fn lane_stroke(&self) -> Option<&lanes::How> {
        let how = self.arrange.strands.how()?;
        (self.tool_in_lane() != Tool::Pointer && self.hands.lane.is_some()).then_some(how)
    }
    pub(in crate::studio) fn hands_at(&self) -> (f32, f32) {
        self.hands.at
    }
    /// The number of the lane under a hit.
    fn lane_hit(&self, a: Action) -> Option<usize> {
        match a {
            Action::Arrange(arrange::Part::Strand(Part::Graph(n))) => Some(n.into()),
            Action::Tempo(pace::Part::Graph) => {
                let mut seen = self.arrange.strands.seen.iter();
                seen.position(|s| s.place.param == Param::Tempo)
            }
            _ => None,
        }
    }
    /// What the tool in hand does there, for a lane that shows automation clips.
    pub fn lane_about(&self, a: Action) -> Option<&'static str> {
        let s = self.arrange.strands.seen.get(self.lane_hit(a)?)?;
        self.blocky(&s.place).then(|| self.blocks_about())
    }
    /// Ctrl on marked time of a lane moves what is in it.
    pub(super) fn lane_takes_along(&self, a: Action, held: Held) -> bool {
        let l = &self.arrange.strands;
        let (Some(n), Some(mark), true) = (self.lane_hit(a), l.mark, held.ctrl && !held.alt) else {
            return false;
        };
        // Over automation clips Ctrl lends out the pointer, as over other clips.
        let mine = |s: &lanes::Seen| {
            l.marks(s.place.owner, &s.place.param) && !self.blocky(&s.place)
        };
        let marked = l.seen.get(n).is_some_and(mine);
        let (x, y) = self.hands.at;
        marked && self.strand_zone(n, mark, x, y).is_some()
    }
    /// A press in a lane. The lane goes on with it, and knows the tool.
    pub(super) fn lane_press(&mut self, tool: Tool, second: bool) -> Result<bool> {
        let own = self.hands.arrange;
        let m = self.midi.roll.mods;
        self.hands.lane = Some((tool, second));
        // Shift that extends marked time does not free it from the grid.
        self.hands.eager = tool == Tool::Time;
        if tool != own || second {
            // What chose the tool means nothing else until the button is up.
            self.hands.masked = (m.ctrl, m.alt);
            self.modifiers(m.shift, m.ctrl, m.alt);
        }
        self.inspector.focus = false;
        self.midi.sheet.slot = None;
        Ok(false)
    }

    // --------------------------------------------------------------- keys

    pub(super) fn lane_use(&mut self, tool: Tool, second: bool) -> Result<()> {
        let place = self.arrange.strands.at.clone().context(lanes::NO_LANE)?;
        let at = self.cursor.min(self.now.session.end());
        if self.blocks_use(&place, tool, second)? {
            return Ok(());
        }
        match tool {
            Tool::Pointer => self.lane_nearest(&place, at, second),
            Tool::Time => {
                let Some(from) = self.hands.began.take().filter(|f| *f != at) else {
                    self.hands.began = Some(at);
                    self.status =
                        say("Marking begins here   •   Move the playhead and use the tool again").into();
                    return Ok(());
                };
                self.strand_mark_between((from.min(at), from.max(at)), second)
            }
            // `tool_used` says so before.
            Tool::Audition | Tool::Spray => Ok(()),
            Tool::Pencil if second => self.lane_rub(&place, at),
            Tool::Pencil => self.strand_key(Key::Use),
            Tool::Knife => self.strand_cut_here(second),
            Tool::Eraser if second => self.lane_rub(&place, at),
            Tool::Eraser => {
                let l = &self.arrange.strands;
                if l.mark.is_none() && l.chosen.is_empty() {
                    self.lane_nearest(&place, at, false)?;
                }
                self.strand_key(Key::Delete)
            }
        }
    }
    fn lane_nearest(&mut self, place: &Place, at: u64, more: bool) -> Result<()> {
        let points = self.strand_points(place.owner, &place.param);
        let near = points.iter().min_by_key(|p| p.at.abs_diff(at));
        let near = near.context(NEAR)?.at;
        self.strand_pick(place, near, more);
        Ok(())
    }
    /// Clear marked time or one step of the grid, and leave the lines around it
    /// as they are.
    fn lane_rub(&mut self, place: &Place, at: u64) -> Result<()> {
        let l = &self.arrange.strands;
        let (span, curves) = match l.mark {
            Some(span) => (span, l.marked.clone()),
            None => (self.cell_at(at), vec![(place.owner, place.param.clone())]),
        };
        let (clips, curves): (Vec<_>, Vec<_>) =
            curves.into_iter().partition(|(o, p)| self.blocky_lane(*o, p));
        let edits = curves.into_iter().map(|(o, p)| {
            let points = lanes::hollow(&self.strand_points(o, &p), span);
            (o, p, points)
        });
        let edits = edits.collect();
        let rub = |s: &mut Session| {
            let mut each = clips.iter();
            each.try_for_each(|(o, p)| s.rub_blocks(*o, p, span).map(drop))
        };
        if !self.strand_apply_with("Erase part of automation", None, edits, rub)? {
            self.status = say("Nothing to erase here").into();
            return Ok(());
        }
        self.arrange.strands.chosen.clear();
        self.status = say("Part of the curve erased   •   Ctrl+Z to undo").into();
        Ok(())
    }

    // ----------------------------------------------------------- marked time

    /// Time is marked in lanes and on no track, and these have the keys.
    pub(in crate::studio) fn lanes_only(&self) -> bool {
        self.strands_ready() && self.arrange.strands.mark.is_some()
    }
    /// What an edit of time does to clips and their curves, done to the curves
    /// that are marked and to nothing else.
    pub(in crate::studio) fn lane_time(&mut self, label: &str, what: Time) -> Result<()> {
        let l = &self.arrange.strands;
        let (a, b) = l.mark.context(NO_TIME)?;
        // Automation clips go along as clips, whatever their lane shows.
        let known = |c: &(Owner, Param)| self.now.session.held(c.0, &c.1).is_some();
        let (marked, locked) = self.strand_unlocked(l.marked.clone())?;
        let (clips, curves): (Vec<_>, Vec<_>) = marked.into_iter().partition(known);
        let edits: Vec<(Owner, Param, Vec<Point>)> = curves
            .into_iter()
            .map(|(o, p)| {
                let points = timed(&self.strand_points(o, &p), (a, b), what);
                (o, p, points)
            })
            .collect();
        let some = !clips.is_empty() || edits.iter().any(|e| !e.2.is_empty());
        ensure!(some, "No curve in the marked time");
        self.strand_apply_with(label, None, edits, |s| {
            s.time_curves((a, b), what, &clips).map(drop)
        })?;
        let len = b - a;
        let l = &mut self.arrange.strands;
        l.chosen.clear();
        match what {
            Time::Delete => {
                l.mark = None;
                l.marked.clear();
                self.cursor = a.min(self.now.session.end());
            }
            Time::Again(1) => l.mark = Some((b, b + len)),
            _ => {}
        }
        self.status = said!("{label}   •   Ctrl+Z to undo", label = lang::known(label));
        self.arrange.strands.kept = locked;
        Ok(())
    }
    /// Curves that are marked together with tracks.
    pub(in crate::studio) fn curves_beside(&self) -> Vec<(Owner, Param)> {
        let s = &self.now.session;
        let known = |c: &&(Owner, Param)| auto::points(s, c.0, &c.1).is_some();
        self.arrange.curves.iter().filter(known).cloned().collect()
    }
    /// These, and lanes that go along with the clips of a folder all of whose
    /// tracks are marked.
    pub(in crate::studio) fn curves_around(&self) -> Vec<(Owner, Param)> {
        let mut all = self.curves_beside();
        let lanes = self.arrange.lanes.as_deref();
        for c in lanes.map_or(vec![], |l| self.now.session.folder_lanes(l)) {
            if !all.contains(&c) {
                all.push(c);
            }
        }
        all
    }
    /// Those whose track is not marked. Edits that move time take every curve
    /// of a marked track along as it is.
    pub(in crate::studio) fn curves_apart(&self) -> Vec<(Owner, Param)> {
        let mut all = self.curves_around();
        let lanes = self.arrange.lanes.as_ref();
        all.retain(|c| match c.0 {
            Owner::Track(i) => lanes.is_some_and(|l| !l.contains(&i)),
            _ => lanes.is_some(),
        });
        all
    }
}
