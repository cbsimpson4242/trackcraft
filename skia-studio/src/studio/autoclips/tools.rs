// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools in a lane that shows automation clips. They do there what they do
//! to the clips in the row of a track:
//!
//! - The pointer selects, moves, copies and trims. That is in `pointer.rs`.
//! - The time tool marks time, over other lanes as well, and never changes a
//!   value. In a lane of points, marked time has handles.
//! - The pencil makes a clip of the time that it is dragged over, which sounds
//!   the same. A click makes one of a bar, or selects the one there.
//! - The knife splits what it is drawn through, with Alt at every line of the
//!   grid. Lanes of points on its way get points.
//! - The eraser deletes what it touches, with Alt only a part of it. What is
//!   below is heard again.
//!
//! Where clips and marked time are in lanes, keys that delete, split and turn
//! around do that to the marked time, unless clips are selected.
use super::{
    super::{edit::Edits, pointer::How},
    *,
};
use session::ranges::curves::Time;

impl Studio {
    /// The same for a setting: its own lane is about automation clips.
    pub(in crate::studio) fn blocky_lane(&self, owner: Owner, param: &Param) -> bool {
        self.blocky(&Place::new(owner, param.clone()))
    }
    /// Automation clips, or what is known of them, are others than in `old`.
    pub(in crate::studio::strands) fn blocks_differ(&self, old: &Session) -> bool {
        let s = &self.now.session;
        let owners = s.owners();
        owners
            .iter()
            .any(|o| s.shelf(*o).clips != old.shelf(*o).clips)
    }
    /// A press of a tool in such a lane. False for the time tool, which goes on
    /// as in every lane.
    pub(in crate::studio::strands) fn blocks_tool(
        &mut self,
        n: usize,
        at: u64,
        x: f32,
        y: f32,
    ) -> Result<bool> {
        let part = self.tool_second();
        let grip = match self.strand_hand_tool() {
            Tool::Point => return self.blocks_begin(n, x, y).map(|_| true),
            Tool::Range | Tool::Knife => return Ok(false),
            Tool::Erase => Grip::Rub(part.then(|| self.strand_line(self.strand_spot(n, x, y).0))),
            _ => Grip::Draw(at),
        };
        let place = self.strand_place(n as u16)?;
        self.blocks_pick(vec![]);
        self.strand_hold(How::Block(grip), place, x, y);
        self.status = grip.about().into();
        if let (Some(h), Grip::Rub(_)) = (&mut self.arrange.strands.held, grip) {
            h.picked.clear();
            h.trail = (x, y);
            self.strand_motion(x, y);
        }
        Ok(true)
    }
    /// Lanes of clips between two heights of the screen.
    fn blocks_lanes(&self, from: f32, to: f32) -> Vec<usize> {
        let (a, b) = (from.min(to), from.max(to));
        let seen = self.arrange.strands.seen.iter().enumerate();
        let own = self.arrange.strands.held.as_ref().map(|h| &h.at);
        // A drag below a strip of the mixer stays there.
        let cell = own.filter(|p| p.cell);
        let seen = seen.filter(|(_, s)| match cell {
            Some(p) => s.place == *p,
            None => !s.place.cell,
        });
        let over = |n: usize| {
            self.strand_rect(n)
                .is_some_and(|r| r.1 <= b && a < r.1 + r.3)
        };
        let mine = seen.filter(|(n, s)| !s.folded && self.blocky(&s.place) && over(*n));
        mine.map(|(n, _)| n).collect()
    }
    /// What the eraser has touched by now is gone.
    pub(super) fn blocks_rub(&mut self, part: Option<u64>, x: f32, y: f32) {
        let Some(h) = &self.arrange.strands.held else {
            return;
        };
        let (base, last, from) = (h.base.session.clone(), h.trail, h.from);
        let mut hit = h.picked.clone();
        let old = std::mem::replace(&mut self.now.session, base);
        let done = match part {
            None => {
                // Whatever lies between two places of a fast pointer counts.
                let (dx, dy) = (x - last.0, y - last.1);
                let count = (dx.hypot(dy) / 3.).ceil().clamp(1., 400.);
                for k in 0..=count as i32 {
                    let t = k as f32 / count;
                    let (px, py) = (last.0 + dx * t, last.1 + dy * t);
                    for n in self.blocks_lanes(py, py) {
                        let place = &self.arrange.strands.seen[n].place;
                        let frame = self.strand_spot(n, px, py).0 as u64;
                        let held = self.now.session.held(place.owner, &place.param);
                        let over = held.and_then(|h| Some(h.blocks[h.over(frame)?].at));
                        let over = over.map(|at| at_of(place, at));
                        hit.extend(over.filter(|p| !hit.contains(p)));
                    }
                }
                self.now.session.delete_blocks(&hit)
            }
            Some(from_frame) => {
                let to = self.blocks_lanes(from.1, y);
                let lanes: Vec<Place> = to
                    .iter()
                    .map(|n| self.arrange.strands.seen[*n].place.clone())
                    .collect();
                let own = self.arrange.strands.held.as_ref().map(|h| h.at.clone());
                let mut seen = self.arrange.strands.seen.iter();
                let own = own.filter(|p| p.cell);
                let own = own.and_then(|p| seen.position(|s| s.place == p));
                let n = own.or_else(|| self.strand_at(from.1)).unwrap_or(0);
                let to = self.strand_line(self.strand_spot(n, x, y).0);
                let span = match from_frame == to {
                    true => self.cell_at(from_frame),
                    false => (from_frame.min(to), from_frame.max(to)),
                };
                let s = &mut self.now.session;
                let mut each = lanes.iter();
                each.try_for_each(|p| s.rub_blocks(p.owner, &p.param, span).map(drop))
            }
        };
        if let Err(e) = done {
            self.now.session = old;
            self.status = said!("{e:#}", e);
            return;
        }
        self.status = match (part, hit.len()) {
            (Some(_), _) => say("Part of automation clips to delete").into(),
            (None, 0) => say("Drag over automation clips to delete them").into(),
            (None, n) => said!("{what} to delete", what = arrange::count(n, "automation clip")),
        };
        self.blocks_hear(&old);
        if let Some(h) = &mut self.arrange.strands.held {
            (h.picked, h.trail) = (hit, (x, y));
        }
    }
    /// A click of the pencil: the clip there, or a new one of a bar.
    pub(super) fn blocks_draw_here(&mut self, place: &Place, at: u64, x: f32) -> Result<()> {
        let seen = &self.arrange.strands.seen;
        let n = seen.iter().position(|s| s.place == *place).context(NONE)?;
        let frame = self.strand_spot(n, x, 0.).0 as u64;
        let held = self.now.session.held(place.owner, &place.param);
        if let Some(at) = held.and_then(|h| Some(h.blocks[h.over(frame)?].at)) {
            self.blocks_pick(vec![at_of(place, at)]);
            self.blocks_say();
            return Ok(());
        }
        let map = self.now.session.sections();
        let bar = tempo::at(&map, at).measure();
        let end = tempo::frame(&map, tempo::beat(&map, at as f64) + bar);
        // It ends where the next one begins.
        let next = self.now.session.blocks(place.owner, &place.param).iter();
        let next = next.map(|b| b.at).find(|b| *b > at).unwrap_or(MAX_FRAMES);
        let span = (at, end.max(at + 1).min(next));
        self.blocks_new(place, span)
    }
    fn blocks_new(&mut self, place: &Place, span: (u64, u64)) -> Result<()> {
        let (owner, param) = (place.owner, place.param.clone());
        let made = self.blocks_change(Deed::Make, false, |s| s.make_block(owner, &param, span))?;
        self.blocks_pick(vec![made]);
        self.status = say("Made an automation clip. It sounds as before   •   Ctrl+Z to undo").into();
        Ok(())
    }
    /// The knife, while it is held: lanes of clips are cut in the project, and
    /// the others come back for their points.
    pub(in crate::studio::strands) fn blocks_cut_draft(&mut self, all: Edits, at: &[u64]) -> Edits {
        let (clips, rest): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|e| self.blocky_lane(e.0, &e.1));
        if clips.is_empty() {
            return rest;
        }
        let Some(h) = &self.arrange.strands.held else {
            return rest;
        };
        self.now.session = h.base.session.clone();
        for (owner, param, _) in clips {
            if let Err(e) = self.now.session.cut_blocks(owner, &param, at) {
                self.status = said!("{e:#}", e);
            }
        }
        rest
    }
    /// The knife from the keys.
    pub(in crate::studio::strands) fn blocks_cut(
        &mut self,
        lanes: Vec<(Owner, Param)>,
        at: &[u64],
    ) -> Result<()> {
        let n = self.blocks_change(Deed::Split, false, |s| {
            let mut n = 0;
            for (o, p) in &lanes {
                n += s.cut_blocks(*o, p, at)?;
            }
            ensure!(n > 0, "Nothing to split here");
            Ok(n)
        })?;
        self.status = said!("{what}   •   Ctrl+Z to undo", what = arrange::count(n, "cut"));
        Ok(())
    }
    /// Marked time in a lane of clips, while none of them is selected.
    fn blocks_marked(&self, place: &Place) -> bool {
        let l = &self.arrange.strands;
        l.mark.is_some() && l.blocks.picked.is_empty() && self.blocky(place)
    }
    /// What some keys do to the marked time. None if they are about clips.
    pub(super) fn blocks_in_time(&mut self, place: &Place, d: Deed) -> Option<Result<()>> {
        if !self.blocks_marked(place) {
            return None;
        }
        Some(match d {
            Deed::Delete => self.lane_time("Erase automation", Time::Clear),
            Deed::Reverse => self.lane_time("Reverse time in lanes", Time::Reverse),
            Deed::Split => self.strand_cut_here(false),
            Deed::Escape => self.strand_key(Key::Escape),
            _ => return None,
        })
    }
    /// Why they cannot do it. None if they are not about marked time.
    pub(super) fn blocks_time_refusal(
        &self,
        place: &Place,
        d: Deed,
    ) -> Option<Option<&'static str>> {
        let mine = matches!(d, Deed::Delete | Deed::Reverse | Deed::Split | Deed::Escape);
        if !mine || !self.blocks_marked(place) {
            return None;
        }
        let l = &self.arrange.strands;
        let (a, b) = l.mark?;
        let all = |f: &dyn Fn(&Block) -> bool| {
            let mut marked = l.marked.iter();
            marked.any(|(o, p)| self.now.session.blocks(*o, p).iter().any(f))
        };
        let cut = |at: u64| move |x: &Block| x.at < at && at < x.end();
        let some = match d {
            Deed::Escape => true,
            Deed::Split => {
                all(&cut(a))
                    || all(&cut(b))
                    || l.marked.iter().any(|m| !self.blocky_lane(m.0, &m.1))
            }
            _ => l
                .marked
                .iter()
                .any(|(o, p)| !self.strand_points(*o, p).is_empty()),
        };
        Some((!some).then_some(match d {
            Deed::Split => "Nothing to split here",
            _ => super::super::edit::NO_CURVE,
        }))
    }
    /// A tool at the playhead, from the keys. False for those that do there what
    /// they do in every lane.
    pub(in crate::studio) fn blocks_use(
        &mut self,
        place: &Place,
        hand: Hand,
        part: bool,
    ) -> Result<bool> {
        if !self.blocky(place) {
            return Ok(false);
        }
        let at = self.cursor.min(self.now.session.end());
        let here = |a: &Self| {
            let h = a.now.session.held(place.owner, &place.param)?;
            Some(h.blocks[h.over(at)?].clone())
        };
        let mark = self.arrange.strands.mark;
        match hand {
            Hand::Time | Hand::Audition | Hand::Spray => return Ok(false),
            Hand::Pointer => {
                let me = at_of(place, here(self).context(ABSENT)?.at);
                let mut all = self.arrange.strands.blocks.picked.clone();
                if !part {
                    all.clear();
                }
                if !all.contains(&me) {
                    all.push(me);
                }
                self.blocks_pick(all);
                self.blocks_say();
            }
            Hand::Pencil if !part => {
                let span = self.blocks_span();
                self.blocks_new(place, span)?;
            }
            Hand::Knife => {
                let marked = &self.arrange.strands.marked;
                let own = vec![(place.owner, place.param.clone())];
                let lanes = if mark.is_some() { marked.clone() } else { own };
                if lanes.iter().any(|m| !self.blocky_lane(m.0, &m.1)) {
                    return self.strand_cut_here(part).map(|_| true);
                }
                let span = mark.or_else(|| here(self).map(|b| (b.at, b.end())));
                let times = match (span, part) {
                    (Some(span), true) => self.strand_lines(span, at, true),
                    (None, true) => bail!("Mark some time, or put the playhead in a clip"),
                    (_, false) => mark.map_or(vec![at], |(a, b)| vec![a, b]),
                };
                self.blocks_cut(lanes, &times)?;
            }
            Hand::Eraser if !part => {
                if mark.is_some() {
                    return self
                        .lane_time("Erase automation", Time::Clear)
                        .map(|_| true);
                }
                let me = at_of(place, here(self).context(ABSENT)?.at);
                self.blocks_pick(vec![me]);
                self.strand_key(Key::Block(Deed::Delete))?;
            }
            Hand::Pencil | Hand::Eraser => {
                let span = mark.unwrap_or_else(|| self.cell_at(at));
                let marked = self.arrange.strands.marked.clone();
                let own = vec![(place.owner, place.param.clone())];
                let lanes = if mark.is_some() { marked } else { own };
                self.blocks_change(Deed::Delete, false, |s| {
                    let mut some = false;
                    for (o, p) in &lanes {
                        some |= s.rub_blocks(*o, p, span)?;
                    }
                    ensure!(some, "Nothing to erase here");
                    Ok(())
                })?;
                self.status = say("Part of automation clips deleted   •   Ctrl+Z to undo").into();
            }
        }
        Ok(true)
    }
    /// What the tool in hand does in a lane of clips.
    pub fn blocks_about(&self) -> &'static str {
        match self.strand_hand_tool() {
            Tool::Point => match self.arrange.strands.blocks.over {
                Some(o) => o.2.about(),
                None => Grip::New(0).about(),
            },
            Tool::Range => "Drag marks time, over other lanes as well, Alt+drag over all in view",
            Tool::Knife => "Click splits an automation clip, Alt+drag splits at every grid line",
            Tool::Erase => Grip::Rub(None).about(),
            _ => Grip::Draw(0).about(),
        }
    }
}
const ABSENT: &str = "No automation clip at the playhead in this lane";
