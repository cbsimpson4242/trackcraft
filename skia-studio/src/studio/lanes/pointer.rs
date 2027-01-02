// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer in a lane. A press begins something, every movement works out
//! anew what the curves become from what they were, and letting go makes one
//! step to undo of it. Playback hears it all the while.
use super::{
    edit::{swapped, Edits},
    envelope::{land, Hold},
    *,
};
use crate::touch::room;
use session::lanes::{
    draw::{self, Stroke},
    stretch::{pull, push, put, within},
};

/// What a drag makes of the points of a curve.
type Turned = Box<dyn Fn(&[Point]) -> Vec<Point>>;

/// Distances in which the pointer finds a point, an edge, and a value or a
/// line of the grid that is close.
const REACH: f32 = 9.;
const EDGE: f32 = 6.;
const NEAR: f32 = 4.;
/// Room for points at the edges of the tempo lane.
pub const TEMPO_ROOM: f32 = 6.;

/// What is being dragged.
#[derive(Clone, Debug)]
pub enum How {
    /// A press that has not become anything.
    Press,
    /// Selected points, by the one at this frame of the lane.
    Points(Point),
    /// A frame around points: frames and heights on the screen.
    Band((f64, f32), (f64, f32)),
    /// The way after the point at this frame.
    Bend(u64),
    /// Marks time from here on.
    Mark(u64),
    /// The same on all lanes in view.
    MarkAll(u64),
    /// Marked time: its values up and down, its place, one of its ends.
    Body,
    Slide,
    Edge(bool),
    Top,
    Corner(bool),
    Pencil(Stroke),
    Line((u64, f32)),
    Shape((u64, f32)),
    /// Clears from here on, and with true keeps the lines around it.
    Erase(u64, bool),
    /// Adds points to the line from here on, and with true at every line of the
    /// grid.
    Cut(u64, bool),
    /// The setting itself, while it is being written.
    Hand,
    Height(u16),
    /// A lane on its way to another place among those of its owner.
    Order(usize),
    /// Automation clips.
    Block(blocks::Grip),
    /// A handle of the frame around selected points.
    Pull(frame::Pull),
    /// The random range of the selected points, by its upper end or its lower
    /// one, with the chance for new dice.
    Range(bool, u32),
}
pub struct Held {
    pub how: How,
    /// The lane that it began in.
    pub at: Place,
    pub(super) from: (f32, f32),
    to: (f32, f32),
    /// Where the eraser was last.
    pub(super) trail: (f32, f32),
    pub(super) base: Revision,
    /// Curves as they were.
    pub(super) was: Edits,
    pub(super) chosen: Vec<Chosen>,
    mark: Option<(u64, u64)>,
    /// Automation clips that were selected, the one that is held, and whether
    /// that was among them before.
    pub(super) picked: Vec<session::autoclips::Place>,
    pub(super) block: u64,
    pub(super) chosen_block: bool,
    pub(super) moved: bool,
    /// Playback has to be prepared for a curve that was not there.
    new: bool,
    added: bool,
}
impl Held {
    /// It changes this curve.
    pub(super) fn has(&self, owner: Owner, param: &Param) -> bool {
        self.was.iter().any(|w| w.0 == owner && w.1 == *param)
    }
}
impl How {
    fn label(&self) -> &'static str {
        match self {
            How::Points(_) => "Move points",
            How::Bend(_) => "Bend automation",
            How::Body => "Shift automation",
            How::Slide => "Move automation",
            How::Edge(_) => "Stretch automation",
            How::Top => "Scale automation",
            How::Corner(_) => "Tilt automation",
            How::Pencil(_) => "Draw automation",
            How::Line(_) => "Draw a line",
            How::Shape(_) => "Draw a shape",
            How::Erase(..) => "Erase automation",
            How::Cut(..) => "Cut automation",
            How::Height(_) => "Height of a lane",
            How::Block(g) => g.label(),
            How::Pull(p) => p.label(),
            How::Range(..) => "Random range",
            _ => "Automation",
        }
    }
}
impl Lanes {
    pub fn how(&self) -> Option<&How> {
        self.held.as_ref().map(|h| &h.how)
    }
    /// The frame around points: frames and heights, the smaller ones first.
    pub fn band(&self) -> Option<((f64, f32), (f64, f32))> {
        match self.how()? {
            How::Band(a, b) => Some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))),
            _ => None,
        }
    }
}

impl Studio {
    // ------------------------------------------------------------- geometry

    /// Where a lane is now, also outside of the view.
    pub fn strand_rect(&self, n: usize) -> Option<(f32, f32, f32, f32)> {
        if self.arrange.strands.seen.get(n)?.place.cell {
            // Where it was drawn last, below its strip.
            let own = Action::Arrange(Spot::Strand(Part::Graph(n as u16)));
            let h = self.hits.iter().find(|h| h.action == own)?;
            return Some((h.x, h.y, h.w, h.h));
        }
        let field = self.field()?;
        let a = &self.arrange;
        let l = &a.strands;
        let s = l.seen.get(n)?;
        let pinned = field.y - l.head;
        let y = match s.row {
            _ if s.place.param == Param::Tempo => pinned + s.top,
            None => pinned + self.tempo.height() + s.top - l.slid,
            Some(r) => field.y + a.above(r) - a.above(self.first) - l.inside(self.first) + s.top,
        };
        Some((field.x, y, field.w, s.h))
    }
    pub fn strand_room(param: &Param) -> f32 {
        match param {
            Param::Tempo => TEMPO_ROOM,
            _ => ROOM,
        }
    }
    /// Frame and value at a place of the screen, both between their steps.
    pub(super) fn strand_spot(&self, n: usize, x: f32, y: f32) -> (f64, f32) {
        let Some((lx, ly, lw, lh)) = self.strand_rect(n) else {
            return (self.cursor as f64, 0.);
        };
        let seen = &self.arrange.strands.seen[n];
        let param = &seen.place.param;
        let room = Self::strand_room(param);
        let title = self.strand_title(seen);
        let (ly, lh) = (ly + title, lh - title);
        let t = f64::from((x - lx) / lw.max(1.));
        let frame = self.start as f64 + self.span as f64 * t;
        let up = 1. - (y - ly - room) / (lh - 2. * room).max(1.);
        let (low, high) = self.strand_reach(param);
        (frame.clamp(0., MAX_FRAMES as f64), low + up * (high - low))
    }
    /// The height of a value in a lane.
    pub(super) fn strand_height_of(&self, n: usize, v: f32) -> f32 {
        let Some((_, y, _, h)) = self.strand_rect(n) else {
            return 0.;
        };
        let seen = &self.arrange.strands.seen[n];
        let param = &seen.place.param;
        let room = Self::strand_room(param);
        let title = self.strand_title(seen);
        let (y, h) = (y + title, h - title);
        let (low, high) = self.strand_reach(param);
        y + room + (h - 2. * room) * (1. - (v - low) / (high - low))
    }
    pub(super) fn strand_x(&self, n: usize, at: u64) -> f32 {
        let Some((x, _, w, _)) = self.strand_rect(n) else {
            return 0.;
        };
        x + w * ((at as f64 - self.start as f64) / self.span.max(1) as f64) as f32
    }
    /// The grid, or any frame while Shift makes everything finer.
    pub(super) fn strand_line(&self, frame: f64) -> u64 {
        let end = self.song();
        match self.midi.roll.mods.shift {
            true => (frame.round() as u64).min(end),
            false => self.grid(frame).min(end),
        }
    }
    /// The same for something that was at `origin` and follows the pointer.
    fn strand_line_from(&self, origin: u64, frame: f64) -> u64 {
        match self.midi.roll.mods.shift {
            true => self.strand_line(frame),
            false => self.snap_from(origin, frame).min(self.song()),
        }
    }
    /// A value that the setting can take, and one that is close and round.
    fn strand_land(&self, n: usize, v: f32, others: &[f32]) -> f32 {
        let p = &self.arrange.strands.seen[n].place;
        let scale = self.strand_scale(p.owner, &p.param);
        if p.param == Param::Tempo {
            let bpm = auto::song::plain(v.clamp(0., 1.));
            let to = match self.midi.roll.mods.shift {
                true => (bpm * 100.).round() / 100.,
                false => bpm.round(),
            };
            return auto::song::norm(to.clamp(20., 666.));
        }
        let v = v.clamp(0., 1.);
        if scale.is_some_and(|s| s.steps() > 0) || self.midi.roll.mods.shift || !self.snap {
            return land(scale, v);
        }
        let here = self.strand_height_of(n, v);
        let round = [0., 0.25, 0.5, 0.75, 1., self.strand_rest(p.owner, &p.param)];
        let all = round.iter().chain(others).copied();
        let far = |x: &f32| (self.strand_height_of(n, *x) - here).abs();
        let near = all.min_by(|a, b| far(a).total_cmp(&far(b)));
        near.filter(|x| far(x) <= NEAR).unwrap_or(v)
    }
    /// The point of a lane under the pointer.
    pub(super) fn strand_near(&self, n: usize, x: f32, y: f32) -> Option<u64> {
        let p = &self.arrange.strands.seen[n].place;
        let points = self.strand_points(p.owner, &p.param);
        let reach = room::reach(REACH);
        // Only those that can be that close are looked at.
        let (a, b) = (
            self.strand_spot(n, x - reach, y).0,
            self.strand_spot(n, x + reach, y).0,
        );
        let i = points.partition_point(|q| (q.at as f64) < a.floor());
        let k = points.partition_point(|q| q.at as f64 <= b.ceil());
        points[i..k.max(i)]
            .iter()
            .filter_map(|q| {
                let (dx, dy) = (
                    self.strand_x(n, q.at) - x,
                    self.strand_height_of(n, q.value) - y,
                );
                let far = dx * dx + dy * dy;
                (far <= reach * reach).then_some((far, q.at))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|f| f.1)
    }
    /// The lane of the arrangement at a height of the screen.
    pub(super) fn strand_at(&self, y: f32) -> Option<usize> {
        let seen = &self.arrange.strands.seen;
        (0..seen.len()).find(|n| {
            let open = !seen[*n].folded && !seen[*n].place.cell;
            let r = self.strand_rect(*n).filter(|_| open);
            r.is_some_and(|(_, ry, _, rh)| (ry..ry + rh).contains(&y))
        })
    }
    /// The lane that a drag from another one has come to. One below a strip of the
    /// mixer has its time for itself, so that a drag in it stays there.
    pub(super) fn strand_aimed(&self, n: usize, y: f32) -> usize {
        match self.arrange.strands.seen[n].place.cell {
            true => n,
            false => self.strand_at(y).unwrap_or(n),
        }
    }
    /// The value under the pointer is on show while it is over a curve.
    pub(in crate::studio) fn strand_hover(&mut self, x: f32, y: f32) {
        let n = match self.hover {
            Some(Action::Arrange(Spot::Strand(Part::Graph(n)))) => Some(usize::from(n)),
            Some(Action::Tempo(pace::Part::Graph)) => self.strand_tempo_lane(),
            _ => None,
        };
        let n = n.filter(|n| *n < self.arrange.strands.seen.len());
        self.arrange.strands.over = n.map(|n| {
            let (frame, v) = self.strand_spot(n, x, y);
            (n, self.strand_line(frame), self.strand_land(n, v, &[]))
        });
        self.blocks_hover(n, x);
        self.arrange.strands.pull = n.and_then(|n| Some((n, self.strand_pull(n, x, y)?)));
        let hand = self.strand_hand_tool();
        let l = &self.arrange.strands;
        let marked = n.zip(l.mark).filter(|(n, _)| {
            let p = &l.seen[*n].place;
            hand == Tool::Range && l.marks(p.owner, &p.param) && !self.blocky(p)
        });
        self.arrange.strands.zone = marked.and_then(|(n, m)| self.strand_zone(n, m, x, y));
    }
    pub(in crate::studio) fn strand_tempo_lane(&self) -> Option<usize> {
        let mut seen = self.arrange.strands.seen.iter();
        seen.position(|s| s.place.param == Param::Tempo)
    }

    // ---------------------------------------------------------------- press

    pub(super) fn strand_place(&self, n: u16) -> Result<Place> {
        let seen = self.arrange.strands.seen.get(usize::from(n));
        Ok(seen.context("This lane is gone")?.place.clone())
    }
    pub(super) fn strand_hold(&mut self, how: How, at: Place, x: f32, y: f32) {
        let l = &self.arrange.strands;
        self.arrange.strands.held = Some(Held {
            how,
            at,
            from: (x, y),
            to: (x, y),
            trail: (x, y),
            base: self.now.clone(),
            was: vec![],
            chosen: l.chosen.clone(),
            mark: l.mark,
            picked: l.blocks.picked.clone(),
            block: 0,
            chosen_block: false,
            moved: false,
            new: false,
            added: false,
        });
    }
    pub(in crate::studio) fn strand_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        self.arrange.focus = !self.row_has(part);
        self.inspector.focus = false;
        match part {
            Part::Open(o) => self.strand_open(o),
            Part::Bar(o) => {
                self.strand_select(o);
                let mut seen = self.arrange.strands.seen.iter();
                if let Some(s) = seen.find(|s| s.place.owner == o && !s.place.cell) {
                    let place = s.place.clone();
                    self.strand_give(place);
                    self.strand_say();
                }
                Ok(())
            }
            Part::Add(o) => self.strand_choose(o),
            Part::Reads(o) => self.strand_listen(o),
            Part::Mode(o) => {
                self.strand_step_mode(o, 1);
                Ok(())
            }
            Part::Back(o) => self.strand_return(o, None),
            Part::Tool(t) => {
                self.strand_tool(t);
                Ok(())
            }
            Part::Do(what) => self.strand_do(what, 1),
            Part::Name(n) => {
                let place = self.strand_place(n)?;
                self.strand_select(place.owner);
                self.strand_give(place.clone());
                self.strand_say();
                if place.cell {
                    return Ok(());
                }
                if self.wave.twice() && !place.cover {
                    self.wave_clicks(1);
                    return self.strand_fold(&place);
                }
                self.strand_hold(How::Press, place, x, y);
                Ok(())
            }
            Part::Fold(n) => {
                let place = self.strand_place(n)?;
                self.strand_fold(&place)
            }
            Part::Shut(n) => {
                let place = self.strand_place(n)?;
                self.strand_close(&place)
            }
            Part::Power(n) => {
                let p = self.strand_place(n)?;
                self.strand_power(p.owner, &p.param)
            }
            Part::Device(n) => {
                let p = self.strand_place(n)?;
                self.strand_device(p.owner, &p.param)
            }
            Part::Kind(n) => {
                let place = self.strand_place(n)?;
                self.strand_kind_step(&place, 1)
            }
            Part::Rule(n) => {
                let place = self.strand_place(n)?;
                self.strand_rule_step(&place, 1)
            }
            Part::Into(n) => {
                let p = self.strand_place(n)?;
                self.strand_write_into(p.owner, &p.param)
            }
            Part::Blocks(n) => {
                let place = self.strand_place(n)?;
                self.strand_select(place.owner);
                self.strand_give(place);
                self.strand_key(Key::Block(blocks::Deed::Mode))
            }
            Part::Edge(n) => {
                let place = self.strand_place(n)?;
                let h = self.arrange.strands.seen[usize::from(n)].h;
                self.strand_hold(How::Height(h as u16), place, x, y);
                Ok(())
            }
            Part::Graph(n) => self.strand_begin(usize::from(n), x, y),
            Part::List => Ok(()),
            Part::Pick(_) | Part::Turn(_) | Part::Used | Part::Last | Part::Every => {
                self.strand_find_part(part)
            }
        }
    }
    /// The pointer went down on the tempo curve while another tool than the one
    /// for points is chosen. False if it is that one.
    pub(in crate::studio) fn strand_on_tempo(&mut self, x: f32, y: f32) -> Result<bool> {
        let Some(n) = self.strand_tempo_lane() else {
            return Ok(false);
        };
        self.strand_give(Place::new(Owner::PROJECT, Param::Tempo));
        if self.strand_hand_tool() == Tool::Point {
            self.arrange.strands.drop_marks();
            return Ok(false);
        }
        self.strand_begin(n, x, y)?;
        Ok(true)
    }
    /// The points that the tempo lane has selected, after its own drag.
    pub(in crate::studio) fn strand_tempo_picked(&mut self) {
        let times = self.envelope.selected.clone();
        let on = self.on_tempo() && self.arrange.strands.focus;
        if on {
            let l = &mut self.arrange.strands;
            l.drop_marks();
            l.put(Owner::PROJECT, &Param::Tempo, times);
        }
    }
    fn strand_begin(&mut self, n: usize, x: f32, y: f32) -> Result<()> {
        let place = self.strand_place(n as u16)?;
        let (owner, param) = (place.owner, place.param.clone());
        self.strand_select(owner);
        self.strand_give(place.clone());
        self.arrange.strands.pen = None;
        let writes = self.strand_writes(owner) && param != Param::Tempo;
        if writes {
            self.strand_hold(How::Hand, place, x, y);
            self.strand_move(x, y);
            return Ok(());
        }
        self.editable()?;
        let (frame, v) = self.strand_spot(n, x, y);
        let at = self.strand_line(frame);
        if self.blocky(&place) && self.blocks_tool(n, at, x, y)? {
            return Ok(());
        }
        let value = self.strand_land(n, v, &[]);
        let mods = self.midi.roll.mods;
        let twice = self.wave.twice();
        let fresh = self.arrange.strands.fresh.take();
        let second = self.tool_second();
        let how = match self.strand_hand_tool() {
            Tool::Point => {
                let found = self.strand_near(n, x, y);
                let cap = self
                    .strand_cap(n, x, y)
                    .filter(|_| !mods.shift && !mods.alt && !mods.ctrl);
                if cap.is_some() || mods.ctrl && mods.alt {
                    let how = self.strand_range_grab(&place, found, cap)?;
                    self.strand_hold(how, place, x, y);
                    self.strand_was();
                    return Ok(());
                }
                let pull = self
                    .strand_pull(n, x, y)
                    .filter(|_| !mods.shift && !mods.alt);
                if mods.alt {
                    return self.strand_bend_at(place, frame, x, y);
                }
                if mods.ctrl && pull.is_none() {
                    let at = found.context("Ctrl+click a point to add it to the selection")?;
                    let l = &mut self.arrange.strands;
                    l.mark = None;
                    l.marked.clear();
                    let mut times = l.times(owner, &param).to_vec();
                    match times.iter().position(|t| *t == at) {
                        Some(i) => drop(times.remove(i)),
                        None => times.push(at),
                    }
                    l.put(owner, &param, times);
                    self.strand_say();
                    return Ok(());
                }
                if let Some(pull) = pull {
                    How::Pull(pull)
                } else if mods.shift && found.is_none() {
                    How::Band((frame, y), (frame, y))
                } else if let Some(at) = found {
                    let l = &mut self.arrange.strands;
                    (l.mark, l.fresh) = (None, None);
                    l.marked.clear();
                    if !l.times(owner, &param).contains(&at) {
                        l.chosen.clear();
                        l.put(owner, &param, vec![at]);
                    }
                    self.strand_say();
                    if twice && fresh != Some(at) {
                        self.wave_clicks(1);
                        return self.strand_ask(Ask::Point);
                    }
                    let points = self.strand_points(owner, &param);
                    let i = points.partition_point(|p| p.at < at);
                    How::Points(points[i])
                } else {
                    return self.strand_add(place, at, value, x, y);
                }
            }
            Tool::Range if second => return self.strand_mark_all(at),
            Tool::Range => self.strand_grip(n, at, x, y),
            Tool::Pencil => {
                let mut stroke = Stroke::default();
                let frame = (frame.round() as u64).min(self.song());
                stroke.to(frame, value);
                How::Pencil(stroke)
            }
            Tool::Line => How::Line((at, value)),
            Tool::Shape => How::Shape((at, value)),
            Tool::Knife => How::Cut(at, second),
            Tool::Erase => How::Erase((frame.round() as u64).min(self.song()), second),
        };
        if param == Param::Tempo && !matches!(how, How::Mark(_)) {
            self.tempo_free()?;
        }
        let pencil = matches!(how, How::Pencil(_) | How::Erase(..) | How::Cut(..));
        if matches!(
            how,
            How::Pencil(_) | How::Line(_) | How::Shape(_) | How::Erase(..) | How::Cut(..)
        ) {
            self.arrange.strands.drop_marks();
        }
        if let How::Mark(at) = how {
            self.arrange.strands.drop_marks();
            self.arrange.strands.marked = vec![(owner, param)];
            self.arrange.strands.mark = None;
            // There is one marked time, here or over tracks.
            self.arrange.unmark();
            self.strand_hold(How::Mark(at), place, x, y);
            return Ok(());
        }
        self.strand_hold(how, place, x, y);
        self.strand_was();
        if pencil {
            self.strand_move(x, y);
        }
        Ok(())
    }
    /// Keep the curves that are about to change as they are.
    fn strand_was(&mut self) {
        let l = &self.arrange.strands;
        let Some(h) = &l.held else { return };
        let list: Vec<(Owner, Param)> = match h.how {
            How::Points(_) | How::Pull(_) | How::Range(..) => l
                .chosen
                .iter()
                .map(|c| (c.owner, c.param.clone()))
                .collect(),
            How::Body | How::Slide | How::Edge(_) | How::Top | How::Corner(_) => l.marked.clone(),
            _ => vec![(h.at.owner, h.at.param.clone())],
        };
        let s = &self.now.session;
        let tempo = |p: &Param| *p == Param::Tempo;
        let new = list
            .iter()
            .any(|(o, p)| !tempo(p) && auto::points(s, *o, p).is_none());
        let was = list
            .into_iter()
            .map(|(o, p)| {
                let points = self.strand_points(o, &p).into_owned();
                (o, p, points)
            })
            .collect();
        if let Some(h) = &mut self.arrange.strands.held {
            (h.was, h.new) = (was, new);
        }
    }
    /// What a press on marked time takes hold of, or else the start of a new
    /// mark.
    fn strand_grip(&self, n: usize, at: u64, x: f32, y: f32) -> How {
        let l = &self.arrange.strands;
        let p = &l.seen[n].place;
        let (Some((a, b)), true) = (l.mark, l.marks(p.owner, &p.param)) else {
            return How::Mark(at);
        };
        if self.blocky(p) && !self.midi.roll.mods.shift {
            // As over the clips of a track: it is marked anew.
            return How::Mark(at);
        }
        match self.strand_zone(n, (a, b), x, y) {
            _ if self.midi.roll.mods.shift => How::Mark(if at.abs_diff(a) < at.abs_diff(b) {
                b
            } else {
                a
            }),
            None => How::Mark(at),
            Some(Zone::Corner(late)) => How::Corner(late),
            Some(Zone::Edge(late)) => How::Edge(late),
            Some(Zone::Top) => How::Top,
            Some(Zone::Body) if self.midi.roll.mods.ctrl => How::Slide,
            Some(Zone::Body) => How::Body,
        }
    }
    /// The part of marked time under the pointer.
    pub fn strand_zone(&self, n: usize, (a, b): (u64, u64), x: f32, y: f32) -> Option<Zone> {
        let (l, r) = (self.strand_x(n, a), self.strand_x(n, b));
        let (_, top, _, h) = self.strand_rect(n)?;
        let reach = room::reach(EDGE);
        if x < l - reach || x > r + reach {
            return None;
        }
        let band = (h * room::or(0.3, 0.5)).min(room::or(12., room::LEAST));
        let high = y < top + band;
        // The ends give way where there is hardly anything between them.
        let edge = reach.min((r - l) / 4.).max(2.);
        Some(if (x - l).abs() <= edge || x < l {
            match high {
                true => Zone::Corner(false),
                false => Zone::Edge(false),
            }
        } else if (x - r).abs() <= edge || x > r {
            match high {
                true => Zone::Corner(true),
                false => Zone::Edge(true),
            }
        } else if high {
            Zone::Top
        } else {
            Zone::Body
        })
    }
    /// A new point, which goes on being dragged.
    fn strand_add(&mut self, place: Place, at: u64, value: f32, x: f32, y: f32) -> Result<()> {
        let (owner, param) = (place.owner, place.param.clone());
        self.arrange.strands.drop_marks();
        self.finish_write();
        self.strand_hold(How::Press, place, x, y);
        self.strand_was();
        let mut all = self.strand_points(owner, &param).into_owned();
        let steps = self
            .strand_scale(owner, &param)
            .is_some_and(|s| s.steps() > 0);
        let i = all.partition_point(|p| p.at < at);
        // Like the way that it divides, but without half of a bend.
        let shape = match i.checked_sub(1).map(|k| all[k].shape) {
            Some(auto::Shape::Hold) => auto::Shape::Hold,
            _ if steps => auto::Shape::Hold,
            _ => auto::Shape::Linear,
        };
        let point = Point::new(at, value, shape);
        match all.get_mut(i).filter(|p| p.at == at) {
            Some(p) => p.value = value,
            None => all.insert(i, point),
        }
        let l = &mut self.arrange.strands;
        l.fresh = Some(at);
        l.put(owner, &param, vec![at]);
        let l = &mut self.arrange.strands;
        if let Some(h) = &mut l.held {
            h.how = How::Points(point);
            h.chosen = l.chosen.clone();
            // The drag goes on from the curve that has it.
            h.was[0].2 = all.clone();
            (h.moved, h.added) = (true, true);
        }
        self.strand_draft(vec![(owner, param, all)]);
        self.strand_say();
        Ok(())
    }
    fn strand_bend_at(&mut self, place: Place, frame: f64, x: f32, y: f32) -> Result<()> {
        let points = self.strand_points(place.owner, &place.param);
        let i = points.partition_point(|p| p.at as f64 <= frame);
        ensure!(
            i > 0 && i < points.len(),
            "Alt+drag between two points to bend the line"
        );
        let steps = self.strand_scale(place.owner, &place.param);
        ensure!(steps.is_none_or(|s| s.steps() == 0), edit::STEPS);
        let at = points[i - 1].at;
        self.arrange.strands.drop_marks();
        let (owner, param) = (place.owner, place.param.clone());
        self.arrange.strands.put(owner, &param, vec![at]);
        self.strand_hold(How::Bend(at), place, x, y);
        self.strand_was();
        Ok(())
    }

    // --------------------------------------------------------------- motion

    /// Put curves in the project as they are now, without a step to undo.
    fn strand_draft(&mut self, mut edits: Edits) {
        let held = self.arrange.strands.held.as_ref();
        let new = held.is_some_and(|h| h.new);
        // Blocks have to begin from what they were before the drag. The project of
        // that time is only read and never copied, since this runs with every step
        // of the pointer.
        let over = |s: &Session| edits.iter().any(|e| s.held(e.0, &e.1).is_some());
        let over = held.is_some_and(|h| over(&h.base.session));
        for (owner, param, points) in &mut edits {
            self.strand_fit(*owner, param, points);
            if *param == Param::Tempo {
                self.tempo_draft(std::mem::take(points));
                continue;
            }
            let points = std::mem::take(points);
            let s = &mut self.now.session;
            let held = self.arrange.strands.held.as_ref().filter(|_| over);
            let done = match held {
                Some(h) => s.store_over(&h.base.session, *owner, param, points),
                None => auto::store(s, *owner, param, points),
            };
            if let Err(e) = done {
                self.status = said!("{e:#}", e);
                continue;
            }
            if !new {
                self.strand_play(*owner, param);
            }
        }
    }
    pub(in crate::studio) fn strand_motion(&mut self, x: f32, y: f32) -> bool {
        if self.arrange.strands.held.is_none() {
            return false;
        }
        self.strand_move(x, y);
        true
    }
    fn strand_move(&mut self, x: f32, y: f32) {
        let mods = self.midi.roll.mods;
        let Some(h) = &mut self.arrange.strands.held else {
            return;
        };
        h.to = (x, y);
        let (dx, dy) = (x - h.from.0, y - h.from.1);
        let still = dx.abs().max(dy.abs()) < 3.;
        let draws = matches!(
            h.how,
            How::Pencil(_) | How::Erase(..) | How::Cut(..) | How::Hand | How::Block(blocks::Grip::Rub(..))
        );
        if !h.moved && still && !draws {
            return;
        }
        h.moved = true;
        if let How::Block(grip) = h.how {
            return self.blocks_drag(grip, x, y);
        }
        let (how, at, was) = (h.how.clone(), h.at.clone(), h.was.clone());
        let (chosen, mark) = (h.chosen.clone(), h.mark);
        let seen = &self.arrange.strands.seen;
        let Some(n) = seen.iter().position(|s| s.place == at) else {
            return;
        };
        let (frame, v) = self.strand_spot(n, x, y);
        let (frame0, v0) = {
            let from = self.arrange.strands.held.as_ref().unwrap().from;
            self.strand_spot(n, from.0, from.1)
        };
        let whole = (frame.round() as u64).min(self.song());
        let (owner, param) = (at.owner, at.param.clone());
        let scale = self.strand_scale(owner, &param);
        let steps = scale.is_some_and(|s| s.steps() > 0);
        let close = self.arrange.strands.close;
        let points = was.first().map_or(&[][..], |w| &w.2);
        // A finer way of the pointer with Shift.
        let slow = if mods.shift { 0.1 } else { 1. };
        let one = |points| vec![(owner, param.clone(), points)];
        let edits: Edits = match how {
            How::Block(_) => return,
            How::Pull(pull) => {
                let edits = self.strand_pulled(pull, (frame, dx), (v - v0) * slow);
                return self.strand_draft(edits);
            }
            How::Range(up, chance) => {
                let by = (v - v0) * slow * if up { 1. } else { -1. };
                let edits = self.strand_ranged(&was, &chosen, by, chance);
                self.strand_draft(edits);
                return self.strand_range_say();
            }
            How::Press => {
                if at.cover || dy.abs() < 5. {
                    return;
                }
                let shelf = self.now.session.shelf(owner);
                let to = shelf.at(&param).unwrap_or(0);
                self.strand_way(How::Order(to));
                return self.strand_move(x, y);
            }
            How::Order(_) => {
                let l = &self.arrange.strands;
                let ours = |s: &&Seen| s.place.owner == owner && !s.place.cover;
                let mut to = 0;
                for (k, s) in l.seen.iter().enumerate().filter(|s| ours(&s.1)) {
                    let middle = self.strand_rect(k).map_or(0., |r| r.1 + r.3 / 2.);
                    if y > middle && s.place.param != param {
                        to = self
                            .now
                            .session
                            .shelf(owner)
                            .at(&s.place.param)
                            .map_or(0, |i| i + 1);
                    }
                }
                self.strand_way(How::Order(to));
                return;
            }
            How::Height(from) => {
                let to = (f32::from(from) + dy).round();
                let to = (to as i32).clamp(LOWEST.into(), HIGHEST.into()) as u16;
                // It comes to rest at the usual heights on the way.
                let near = |h: &&u16| h.abs_diff(to) <= 3;
                let to = HEIGHTS.iter().find(near).copied().unwrap_or(to);
                self.now.session.with_shelf(owner, |f| {
                    if param == Param::Tempo && f.at(&param).is_none() {
                        f.rows.insert(0, session::lanes::Row::new(param.clone()));
                    }
                    if let Some(i) = f.at(&param) {
                        (f.rows[i].height, f.rows[i].folded) = (to, false);
                    }
                });
                self.tempo_refresh();
                self.arrange_refresh();
                self.status = said!("Lane {to} high", to);
                return;
            }
            How::Hand => {
                let v = land(scale, v);
                self.take_hold_in(owner, param.clone(), v, Hold::Drag);
                self.status = self.strand_value(owner, &param, v).into();
                return;
            }
            How::Band(from, _) => {
                self.strand_way(How::Band(from, (frame, y)));
                self.strand_catch(&chosen, &param);
                return;
            }
            How::Mark(from) => {
                let to = self.strand_line(frame);
                let (a, b) = (from.min(to), from.max(to));
                let y0 = self.arrange.strands.held.as_ref().map_or(y, |h| h.from.1);
                let (tracks, all) = self.strand_spanned((y0, y), Some(&at));
                let some = (a < b).then_some((a, b));
                if !tracks.is_empty() {
                    // It ended on a track: clips and curves are marked together.
                    let l = &mut self.arrange.strands;
                    (l.mark, l.marked) = (None, vec![(owner, param)]);
                    self.arrange.range = some;
                    self.arrange.mark_on(Some(tracks));
                    self.arrange.curves = all;
                    self.arrange.on = arrange::On::Time;
                    self.say_range();
                    return;
                }
                let other = self.strand_aimed(n, y);
                self.arrange.unmark();
                let l = &mut self.arrange.strands;
                (l.mark, l.marked) = (some, all);
                // The place that is told goes along with the pointer.
                let (_, v) = self.strand_spot(other, x, y);
                self.arrange.strands.over = Some((other, to, self.strand_land(other, v, &[])));
                self.strand_say();
                return;
            }
            How::MarkAll(from) => {
                let to = self.strand_line(frame);
                let (a, b) = (from.min(to), from.max(to));
                self.arrange.strands.mark = (a < b).then_some((a, b));
                self.strand_say();
                return;
            }
            How::Points(held) => {
                let dt = match dx.abs() < 3. && !mods.shift {
                    true => 0,
                    false => {
                        let to = held.at as f64 + (frame - frame0) * f64::from(slow);
                        self.strand_line_from(held.at, to.max(0.)) as i64 - held.at as i64
                    }
                };
                let first = chosen.iter().map(|c| c.times[0]).min().unwrap_or(0);
                let last = chosen.iter().filter_map(|c| c.times.last()).max();
                let last = last.copied().unwrap_or(0);
                let dt = dt.clamp(-(first as i64), (MAX_FRAMES - last) as i64);
                let raw = held.value + (v - v0) * slow;
                let up = match dy.abs() < 3. && !mods.shift {
                    true => 0.,
                    false => {
                        let i = points.partition_point(|p| p.at < held.at);
                        let beside = [i.checked_sub(1), Some(i + 1)];
                        let beside = beside.into_iter().flatten().filter_map(|i| points.get(i));
                        let beside: Vec<f32> = beside.map(|p| p.value).collect();
                        self.strand_land(n, raw, &beside) - held.value
                    }
                };
                let mut now = vec![];
                let mut out: Edits = vec![];
                for (w, c) in was.iter().zip(&chosen) {
                    if w.1 == Param::Tempo {
                        let still = c.times[0] == 0;
                        let dt = if still { 0 } else { dt };
                        out.push((
                            w.0,
                            w.1.clone(),
                            self.tempo_dragged(&w.2, &c.times, held, (dt, up)),
                        ));
                        let times = c.times.iter().map(|t| (*t as i64 + dt) as u64).collect();
                        now.push(Chosen { times, ..c.clone() });
                        continue;
                    }
                    let scale = self.strand_scale(w.0, &w.1);
                    let (all, times) = swapped(&w.2, &c.times, |p| Point {
                        at: (p.at as i64 + dt) as u64,
                        value: match up == 0. {
                            true => p.value,
                            false => land(scale, p.value + up),
                        },
                        ..*p
                    });
                    now.push(Chosen { times, ..c.clone() });
                    out.push((w.0, w.1.clone(), all));
                }
                self.arrange.strands.chosen = now;
                out
            }
            How::Bend(from) => {
                if param == Param::Tempo {
                    self.status = edit::TEMPO_LINES.into();
                    return;
                }
                let mut all = points.to_vec();
                let i = all.partition_point(|p| p.at < from);
                if i + 1 < all.len() {
                    // Up lifts the middle of the line, whichever way it goes.
                    let up = -dy / self.arrange.strands.seen[n].h.max(40.) * 2. * slow;
                    let rises = all[i + 1].value >= all[i].value;
                    let by = match all[i].shape {
                        auto::Shape::Smooth(..) => up,
                        _ if rises => -up,
                        _ => up,
                    };
                    all[i].shape = all[i].shape.turn(by);
                }
                one(all)
            }
            How::Pencil(mut stroke) => {
                let v = match self.midi.roll.mods.ctrl {
                    // Level for as long as Ctrl is held.
                    true => stroke.samples().last().map_or(v, |s| s.1),
                    false => land(scale, self.strand_inked(&param, v)),
                };
                stroke.to(whole, v);
                let inner = draw::freehand(stroke.samples(), close, steps);
                let span = stroke.span().unwrap_or((whole, whole));
                let out = draw::lay(points, span, inner);
                self.strand_way(How::Pencil(stroke));
                one(out)
            }
            How::Line(from) => {
                let to = (self.strand_line(frame), self.strand_land(n, v, &[from.1]));
                let inner = draw::line(from, to, auto::Shape::Linear);
                let span = (from.0.min(to.0), from.0.max(to.0));
                one(draw::lay(points, span, inner))
            }
            How::Shape(from) => {
                let to = self.strand_line(frame);
                let (a, b) = (from.0.min(to), from.0.max(to));
                let reach = match dy.abs() >= 6. {
                    true => {
                        let v = self.strand_land(n, v, &[]);
                        (from.1.min(v), from.1.max(v))
                    }
                    false => self.strand_depth(),
                };
                match a < b {
                    true => one(self.strand_wave(points, (a, b), reach)),
                    false => one(points.to_vec()),
                }
            }
            How::Erase(from, around) => {
                let span = (from.min(whole), from.max(whole));
                match around {
                    true => one(edit::hollow(points, span)),
                    false => one(draw::erase(points, span)),
                }
            }
            How::Cut(from, every) => {
                let to = self.strand_line(frame);
                self.strand_cut_over(n, self.strand_aimed(n, y));
                let span = (from.min(to), from.max(to));
                let all = &self.arrange.strands.held;
                let all = all.as_ref().map_or(vec![], |h| h.was.clone());
                let all = self.blocks_cut_draft(all, &self.strand_lines(span, to, every));
                self.strand_cuts(all, span, to, every)
            }
            How::Body | How::Top | How::Corner(_) => {
                let Some(span) = mark else { return };
                let up = (v - v0) * slow;
                let edit = match how {
                    How::Body => Edit::Shift(up),
                    How::Top => Edit::Scale(self.arrange.strands.anchor, (1. + 2. * up).max(0.)),
                    How::Corner(late) => Edit::Tilt {
                        by: up,
                        from_end: !late,
                    },
                    _ => return,
                };
                was.iter()
                    .filter(|w| !w.2.is_empty())
                    .map(|w| {
                        let scale = self.strand_scale(w.0, &w.1);
                        let out = within(&w.2, span, edit, |v| land(scale, v));
                        (w.0, w.1.clone(), out)
                    })
                    .collect()
            }
            How::Slide | How::Edge(_) => {
                let Some((a, b)) = mark else { return };
                let by = frame - frame0;
                let line = |at: u64| self.strand_line_from(at, (at as f64 + by).max(0.));
                let (now, f): (_, Turned) = match how {
                    How::Slide => {
                        let to = line(a);
                        let f = move |p: &[Point]| {
                            let inner = session::lanes::stretch::lift(p, (a, b));
                            let clean = session::lanes::rest(p, (a, b - 1));
                            put(&clean, to, b - a, &inner)
                        };
                        ((to, to + b - a), Box::new(f))
                    }
                    How::Edge(true) => {
                        let to = line(b).max(a + 1);
                        ((a, to), Box::new(move |p: &[Point]| pull(p, (a, b), to)))
                    }
                    _ => {
                        let to = line(a).min(b - 1);
                        ((to, b), Box::new(move |p: &[Point]| push(p, (a, b), to)))
                    }
                };
                let out = was
                    .iter()
                    .filter(|w| !w.2.is_empty())
                    .map(|w| (w.0, w.1.clone(), f(&w.2)))
                    .collect();
                self.arrange.strands.mark = Some(now);
                out
            }
        };
        self.strand_draft(edits);
        self.strand_told(n, frame, v);
    }
    fn strand_way(&mut self, how: How) {
        if let Some(h) = &mut self.arrange.strands.held {
            h.how = how;
        }
    }
    /// Say what the drag has come to, in the unit of the setting.
    fn strand_told(&mut self, n: usize, frame: f64, v: f32) {
        let p = self.arrange.strands.seen[n].place.clone();
        let at = self.strand_line(frame);
        let value = self.strand_value(p.owner, &p.param, v.clamp(0., 1.));
        self.arrange.strands.over = Some((n, at, v.clamp(0., 1.)));
        let how = self.arrange.strands.how().map_or("", How::label);
        let single = self.arrange.strands.times(p.owner, &p.param).len() == 1;
        if matches!(
            self.arrange.strands.how(),
            Some(How::Points(_) | How::Bend(_))
        ) && single
        {
            return self.strand_say();
        }
        self.status = said!("{how}   •   {value}   •   {strand_time}", how, value, strand_time = self.strand_time(at));
    }
    /// Select the points in the frame, over all lanes that it touches.
    fn strand_catch(&mut self, keep: &[Chosen], began: &Param) {
        let Some((a, b)) = self.arrange.strands.band() else {
            return;
        };
        let tempo = *began == Param::Tempo;
        let own = self.arrange.strands.held.as_ref().map(|h| h.at.clone());
        let mut found: Vec<Chosen> = keep.to_vec();
        for (n, s) in self.arrange.strands.seen.iter().enumerate() {
            if s.folded || (s.place.param == Param::Tempo) != tempo {
                continue;
            }
            // From a lane of the mixer it is about that one alone.
            let cell = own.as_ref().is_some_and(|p| p.cell);
            if s.place.cell != cell || cell && own.as_ref() != Some(&s.place) {
                continue;
            }
            let Some((_, y, _, h)) = self.strand_rect(n) else {
                continue;
            };
            if y > b.1 || y + h < a.1 {
                continue;
            }
            let points = self.strand_points(s.place.owner, &s.place.param);
            let i = points.partition_point(|p| (p.at as f64) < a.0);
            let k = points.partition_point(|p| p.at as f64 <= b.0);
            let inside = |p: &&Point| {
                let at = self.strand_height_of(n, p.value);
                a.1 - 1. <= at && at <= b.1 + 1.
            };
            let times = points[i..k.max(i)].iter().filter(inside).map(|p| p.at);
            let times: Vec<u64> = times.collect();
            let mine = |c: &&mut Chosen| c.owner == s.place.owner && c.param == s.place.param;
            match found.iter_mut().find(mine) {
                Some(c) => c.times.extend(times),
                None => found.push(Chosen {
                    owner: s.place.owner,
                    param: s.place.param.clone(),
                    times,
                }),
            }
        }
        let l = &mut self.arrange.strands;
        l.chosen.clear();
        (l.mark, l.marked) = (None, vec![]);
        for c in found {
            l.put(c.owner, &c.param, c.times);
        }
        let n: usize = l.chosen.iter().map(|c| c.times.len()).sum();
        self.status = said!("{what} selected", what = arrange::count(n, "point"));
    }
    /// Scroll in time while something is held at the edge.
    pub(super) fn strand_edge(&mut self) {
        let Some(h) = self.arrange.strands.held.as_ref().filter(|h| h.moved) else {
            return;
        };
        let across = !matches!(
            h.how,
            How::Press | How::Order(_) | How::Height(_) | How::Hand | How::Bend(_)
        );
        let (x, y) = h.to;
        let field = match h.at.cell {
            true => {
                let n = self.arrange.strands.seen.iter().position(|s| s.place == h.at);
                n.and_then(|n| self.strand_rect(n)).map(|r| (r.0, r.2))
            }
            false => self.field().map(|f| (f.x, f.w)),
        };
        let (Some((left, wide)), true) = (field, across) else {
            return;
        };
        let by = match x {
            x if x < left + 6. => -1,
            x if x > left + wide - 6. => 1,
            _ => return,
        };
        let last = self.arrange.strands.scrolled;
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(60)) {
            return;
        }
        let most = self.song().saturating_sub(self.span) as i64;
        let step = (self.span / 24).max(1) as i64;
        let to = (self.start as i64 + by * step).clamp(0, most) as u64;
        if to == self.start {
            return;
        }
        // What was taken hold of moves with the view.
        let moved = to as f64 - self.start as f64;
        self.start = to;
        let shift = (moved / self.span.max(1) as f64) as f32 * wide;
        let l = &mut self.arrange.strands;
        l.scrolled = Some(Instant::now());
        if let Some(h) = &mut l.held {
            h.from.0 -= shift;
        }
        self.strand_move(x, y);
    }

    // -------------------------------------------------------------- release

    pub(in crate::studio) fn strand_release(&mut self) -> Result<bool> {
        let Some(h) = self.arrange.strands.held.take() else {
            return Ok(false);
        };
        let label = match h.added {
            true => "Add a point",
            false => h.how.label(),
        };
        match h.how {
            How::Hand => {
                self.let_go();
                return Ok(true);
            }
            How::Bend(_) if !h.moved => {
                // A click with Alt goes on to the next shape.
                self.strand_key(Key::Shape(1))?;
                return Ok(true);
            }
            How::Band(..) if !h.moved => {
                self.arrange.strands.drop_marks();
                self.status = say("Nothing selected").into();
                return Ok(true);
            }
            How::Mark(_) if self.arrange.on == arrange::On::Time && self.arrange.range.is_some() => {
                // Whatever is done to it now is done to the clips as well.
                self.arrange.strands.drop_marks();
                self.arrange.strands.focus = false;
                if let (Some((a, _)), true) = (self.arrange.range, self.play.is_none()) {
                    self.cursor = a;
                }
                return Ok(true);
            }
            How::Mark(_) | How::MarkAll(_) if self.arrange.strands.mark.is_none() => {
                self.arrange.strands.drop_marks();
                self.status = say("No time marked   •   Drag to mark some").into();
                return Ok(true);
            }
            How::Order(to) => {
                let param = h.at.param.clone();
                self.strand_shelf("Move a lane", h.at.owner, |f| {
                    let from = f.at(&param)?;
                    f.shift(&param, if to > from { to - 1 } else { to })
                })?;
                return Ok(true);
            }
            How::Height(_) => {
                if h.moved {
                    self.saying = Some(label.into());
                    self.commit_step(h.base);
                    self.saying = None;
                    self.tempo_refresh();
                    self.arrange_refresh();
                }
                return Ok(true);
            }
            How::Block(grip) => return self.blocks_drop(h, grip),
            How::Press | How::Band(..) | How::Mark(_) | How::MarkAll(_) => return Ok(true),
            _ => {}
        }
        if !h.moved {
            return Ok(true);
        }
        if h.at.param == Param::Tempo {
            let Some(points) = self.tempo_drafted() else {
                return Ok(true);
            };
            let keep = self.arrange.strands.chosen.clone();
            let mark = self.arrange.strands.mark;
            let edits = vec![(Owner::PROJECT, Param::Tempo, points)];
            let done = self.strand_apply(label, None, edits)?;
            self.strand_chosen(keep, done);
            self.arrange.strands.mark = mark;
            self.strand_say();
            return Ok(true);
        }
        let now = |o: Owner, p: &Param| auto::points(&self.now.session, o, p).unwrap_or_default();
        let before = |o: Owner, p: &Param| auto::points(&h.base.session, o, p).unwrap_or_default();
        let curves: Vec<(Owner, Param)> = h
            .was
            .iter()
            .filter(|w| now(w.0, &w.1) != before(w.0, &w.1))
            .map(|w| (w.0, w.1.clone()))
            .collect();
        if curves.is_empty() && !self.blocks_differ(&h.base.session) {
            self.now = h.base;
            return Ok(true);
        }
        let list = curves.iter().map(|c| (c.0, &c.1));
        self.strand_commit(label, None, h.base, list, h.new)?;
        self.strand_say();
        Ok(true)
    }
    /// Let go of a drag and undo what it did.
    pub(in crate::studio) fn strand_cancel(&mut self) -> bool {
        let Some(h) = self.arrange.strands.held.take() else {
            return false;
        };
        if matches!(h.how, How::Hand) {
            self.let_go();
            return true;
        }
        if matches!(h.how, How::Block(_)) {
            self.blocks_cancel(h);
            return true;
        }
        self.tempo_drafted();
        self.now = h.base;
        let l = &mut self.arrange.strands;
        (l.chosen, l.mark) = (h.chosen, h.mark);
        if h.added {
            l.chosen.clear();
        }
        if let Some(play) = self.play.as_ref().filter(|_| !h.new) {
            for w in h.was.iter().filter(|w| w.1 != Param::Tempo) {
                play.curve(&self.now.session, w.0, &w.1);
            }
        }
        self.tempo_refresh();
        self.arrange_refresh();
        true
    }
    /// The right button.
    pub(in crate::studio) fn strand_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        self.arrange.focus = !self.row_has(part);
        match part {
            Part::Open(o) | Part::Bar(o) | Part::Add(o) => self.strand_choose(o),
            Part::Mode(o) => {
                self.strand_step_mode(o, -1);
                Ok(())
            }
            Part::Do(what) => self.strand_do(what, -1),
            Part::Kind(n) => {
                let place = self.strand_place(n)?;
                self.strand_kind_step(&place, -1)
            }
            Part::Rule(n) => {
                let place = self.strand_place(n)?;
                self.strand_rule_step(&place, -1)
            }
            Part::Name(n) | Part::Edge(n) => {
                let place = self.strand_place(n)?;
                self.strand_give(place.clone());
                self.strand_size(&place, 1)
            }
            Part::Graph(n) => {
                let place = self.strand_place(n)?;
                self.editable()?;
                self.strand_give(place.clone());
                if self.blocky(&place) {
                    return self.blocks_menu(usize::from(n), x);
                }
                let l = &self.arrange.strands;
                if l.mark.is_some() && self.strand_hand_tool() == Tool::Range {
                    self.arrange.strands.drop_marks();
                    self.status = say("No time marked").into();
                    return Ok(());
                }
                let at = self.strand_near(n.into(), x, y);
                let at = at.context("Right-click a point to remove it")?;
                let points = self.strand_points(place.owner, &place.param);
                let left = draw::erase(&points, (at, at));
                let edits = vec![(place.owner, place.param, left)];
                self.strand_apply("Delete a point", None, edits)?;
                self.strand_tidy();
                self.status = say("Point removed   •   Ctrl+Z to undo").into();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
impl Studio {
    /// Tracks and curves that marking time from one height to another is about.
    /// From lane to lane it is about curves alone, whatever tracks are between.
    /// Where it begins or ends on a track, everything on the way counts.
    pub(in crate::studio) fn strand_spanned(
        &self,
        (from, to): (f32, f32),
        began: Option<&Place>,
    ) -> (Vec<usize>, Vec<(Owner, Param)>) {
        let (top, low) = (from.min(to), from.max(to));
        let seen = &self.arrange.strands.seen;
        if let Some(p) = began.filter(|p| p.cell) {
            return (vec![], vec![(p.owner, p.param.clone())]);
        }
        let tempo = began.is_some_and(|p| p.param == Param::Tempo);
        let mut curves: Vec<(Owner, Param)> = vec![];
        for (n, s) in seen.iter().enumerate() {
            let own = began == Some(&s.place);
            let over = self.strand_rect(n).is_some_and(|r| r.1 <= low && r.1 + r.3 > top);
            let kind = (s.place.param == Param::Tempo) == tempo;
            let one = (s.place.owner, s.place.param.clone());
            let on_way = over && !s.place.cover && !s.place.cell && !s.folded && kind;
            if (own || on_way) && !curves.contains(&one) {
                curves.push(one);
            }
        }
        let Some(field) = self.field().filter(|_| !tempo) else {
            return (vec![], curves);
        };
        let a = &self.arrange;
        let zero = field.y - a.above(self.first) - a.strands.inside(self.first);
        let at = |y: f32| (0..a.rows.len()).find(|r| {
            let top = zero + a.above(*r);
            top <= y && y < top + a.own[*r]
        });
        let home = began.filter(|p| p.cover);
        let home = home.and_then(|p| seen.iter().find(|s| s.place == *p)?.row);
        let ends = match began {
            // On a curve over clips it is about that curve up to the row's end.
            Some(_) => at(to).filter(|r| Some(*r) != home),
            None => Some(0),
        };
        let lane = self.strand_at(to).is_some() && began.is_some();
        if ends.is_none() || lane {
            return (vec![], curves);
        }
        let last = a.rows.len().saturating_sub(1);
        let over = |r: &usize| {
            let y = zero + a.above(*r);
            y <= low.max(zero) && y + a.own[*r] > top || *r == last && top >= y + a.own[*r]
        };
        let mut rows = (0..a.rows.len()).filter(over);
        let first = rows.next();
        let last = rows.next_back().or(first);
        let tracks = first.zip(last).map(|(a, b)| self.tracks_between(a, b));
        (tracks.unwrap_or_default(), curves)
    }
    /// Time on every lane in view, from the pointer on.
    fn strand_mark_all(&mut self, at: u64) -> Result<()> {
        let seen = &self.arrange.strands.seen;
        let own = self.strand_lane()?;
        let tempo = own.param == Param::Tempo;
        let mut all: Vec<(Owner, Param)> = vec![];
        for s in seen.iter().filter(|s| !s.folded && s.place.cell == own.cell) {
            let one = (s.place.owner, s.place.param.clone());
            if (one.1 == Param::Tempo) == tempo && !all.contains(&one) {
                all.push(one);
            }
        }
        let (x, y) = self.hands_at();
        self.arrange.unmark();
        let l = &mut self.arrange.strands;
        l.drop_marks();
        l.marked = all;
        self.strand_hold(How::MarkAll(at), own, x, y);
        Ok(())
    }
    /// The knife has come to another lane. What was there is kept as well.
    fn strand_cut_over(&mut self, from: usize, to: usize) {
        let seen = &self.arrange.strands.seen;
        let Some(h) = &self.arrange.strands.held else {
            return;
        };
        let tempo = h.at.param == Param::Tempo;
        let mut more: Edits = vec![];
        for s in &seen[from.min(to)..=from.max(to)] {
            let (o, p) = (s.place.owner, &s.place.param);
            let known = |e: &(Owner, Param, Vec<Point>)| e.0 == o && e.1 == *p;
            let other = (*p == Param::Tempo) != tempo || s.folded;
            // One over the clips is on the way to nothing.
            let aside = s.place.cover && s.place != h.at;
            if other || aside || h.was.iter().any(known) || more.iter().any(known) {
                continue;
            }
            let points = auto::points(&h.base.session, o, p).unwrap_or_default();
            more.push((o, p.clone(), points));
        }
        let new = |e: &(Owner, Param, Vec<Point>)| e.1 != Param::Tempo && e.2.is_empty();
        let new = more.iter().any(new);
        if let Some(h) = &mut self.arrange.strands.held {
            h.new |= new;
            h.was.extend(more);
        }
    }
    /// Where a knife cuts: at one frame, or at every line of the grid in a
    /// stretch.
    pub(super) fn strand_lines(&self, (a, b): (u64, u64), at: u64, every: bool) -> Vec<u64> {
        match every && a < b {
            true => {
                let around = (a.saturating_sub(1), b + 1);
                self.now.session.step_lines(around, self.snap_step())
            }
            false => vec![at],
        }
    }
    /// Curves with points on their lines there.
    pub(super) fn strand_cuts(
        &self,
        all: Edits,
        (a, b): (u64, u64),
        at: u64,
        every: bool,
    ) -> Edits {
        let times = self.strand_lines((a, b), at, every);
        let one = |(owner, param, mut points): (Owner, Param, Vec<Point>)| {
            if points.is_empty() {
                let v = self.strand_rest(owner, &param);
                points.push(Point::new(times[0], v, auto::Shape::Linear));
            }
            for at in &times {
                auto::cut(&mut points, *at);
            }
            (owner, param, points)
        };
        match times.is_empty() {
            true => all,
            false => all.into_iter().map(one).collect(),
        }
    }
}
/// Parts of marked time that do different things.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Body,
    Top,
    /// The start, or the end with true.
    Edge(bool),
    Corner(bool),
}
