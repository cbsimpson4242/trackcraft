// SPDX-License-Identifier: GPL-3.0-or-later
//! What keys do in a lane: select, move and bend points, change what curves do
//! in marked time, use the tools, and step from lane to lane. One press is one
//! step to undo, and a key that repeats goes on with its last one.
use super::{envelope::land, *};
use session::lanes::{
    draw::{self, Stroke},
    stretch::{again, lift, pull, put, within},
};

/// How soon a key has to come again to go on with the same step.
const RECENT: Duration = Duration::from_millis(900);
/// Most pieces of time a curve can be repeated for.
pub const MOST: u32 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// To another point, or take it along. Moves marked time instead.
    Step(i32),
    Extend(i32),
    /// Change the value. With the pencil, where the pen is.
    Raise(i32),
    RaiseFine(i32),
    Shift(i32),
    ShiftFine(i32),
    Scale(i32),
    Stretch(i32),
    Bend(i32),
    /// Lean the end, or the start.
    Tilt(i32),
    Lean(i32),
    Insert,
    Delete,
    All,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Use,
    Shape(i32),
    Reverse,
    Mirror,
    Thin,
    Mark,
    /// Take the lane above or below into the marked time.
    Reach(i32),
    Lane(i32),
    Order(i32),
    Size(i32),
    Fold,
    /// The next kind of curve of this setting, or the one before.
    Kind(i32),
    Close,
    Escape,
    /// Something about automation clips.
    Block(blocks::Deed),
    /// Random ranges: wider or narrower, none, and new dice.
    Range(i32),
    NoRange,
    Dice,
}
/// What an edit is about.
pub(super) enum Aim {
    Time((u64, u64), Vec<(Owner, Param)>),
    Points(Vec<Chosen>),
}
/// Curves with what they become.
pub(super) type Edits = Vec<(Owner, Param, Vec<Point>)>;

/// Some points of a curve in other places. What is moved takes the place of
/// what it lands on.
pub(super) fn swapped(
    all: &[Point],
    chosen: &[u64],
    f: impl Fn(&Point) -> Point,
) -> (Vec<Point>, Vec<u64>) {
    let picked = |p: &&Point| chosen.binary_search(&p.at).is_ok();
    let mut now: Vec<Point> = all.iter().filter(picked).map(f).collect();
    now.sort_by_key(|p| p.at);
    now.dedup_by_key(|p| p.at);
    let times: Vec<u64> = now.iter().map(|p| p.at).collect();
    let rest = all.iter().filter(|p| !picked(p));
    now.extend(rest.filter(|p| times.binary_search(&p.at).is_err()));
    now.sort_by_key(|p| p.at);
    (now, times)
}
/// The shapes that a line can have, in the order in which they come round.
const SHAPES: [auto::Shape; 5] = [
    auto::Shape::Linear,
    auto::Shape::Hold,
    auto::Shape::Curve(0.5),
    auto::Shape::Curve(-0.5),
    auto::Shape::Smooth(0.5, 0., 1.),
];
pub fn shape_name(s: auto::Shape) -> &'static str {
    use auto::Shape;
    match s {
        Shape::Linear => "Straight",
        Shape::Hold => "Hold",
        Shape::Curve(c) if c > 0. => "Ease in",
        Shape::Curve(_) => "Ease out",
        Shape::Smooth(..) => "S-shape",
    }
}
fn shape_place(s: auto::Shape) -> usize {
    let name = shape_name(s);
    SHAPES
        .iter()
        .position(|x| shape_name(*x) == name)
        .unwrap_or(0)
}
pub(in crate::studio) const NO_LANE: &str = "Open an automation lane first";
pub(super) const NO_AIM: &str = "Select points or mark time first";
pub(super) const NO_MARK: &str = "Mark time in a lane first";
pub(super) const NO_CURVE: &str = "No curve in the marked time";
const AT_START: &str = "Already at the start";
const SHORT: &str = "It cannot get any shorter";
pub(super) const NO_POINTS: &str = "This curve has no points yet";
pub(super) const STEPS: &str = "This setting only takes steps";
pub(super) const TEMPO_LINES: &str = "Tempo moves in straight lines";

/// A curve that is empty between two frames and keeps its lines outside of
/// them.
pub fn hollow(points: &[Point], (a, b): (u64, u64)) -> Vec<Point> {
    let mut all = points.to_vec();
    if all.iter().all(|p| p.at <= a || b <= p.at) {
        return all;
    }
    // Its ends stay where there was something before the first point as well.
    let first = all.first().is_some_and(|p| p.at < a);
    let last = all.last().is_some_and(|p| p.at > b);
    if first {
        auto::cut(&mut all, a);
    }
    if last {
        auto::cut(&mut all, b);
    }
    all.retain(|p| p.at < a || b < p.at || first && p.at == a || last && p.at == b);
    if let (true, Some(p)) = (first && last, all.iter_mut().find(|p| p.at == a)) {
        if p.shape != auto::Shape::Hold {
            p.shape = auto::Shape::Linear;
        }
    }
    all
}

impl Studio {
    // ------------------------------------------------------------- the edits

    fn strand_steps(&self, owner: Owner, param: &Param) -> u32 {
        self.strand_scale(owner, param).map_or(0, |s| s.steps())
    }
    /// Points as the setting can take them: on its steps, and tempo in
    /// hundredths and straight lines.
    pub(super) fn strand_fit(&self, owner: Owner, param: &Param, points: &mut Vec<Point>) {
        use auto::Shape;
        let scale = self.strand_scale(owner, param);
        let steps = scale.is_some_and(|s| s.steps() > 0);
        for p in points.iter_mut() {
            p.value = land(scale, p.value);
            match p.shape {
                _ if steps => p.shape = Shape::Hold,
                Shape::Curve(_) | Shape::Smooth(..) if *param == Param::Tempo => {
                    p.shape = Shape::Linear
                }
                _ => {}
            }
            if *param == Param::Tempo {
                *p = p.plain();
                let bpm = auto::song::plain(p.value).clamp(20., 666.);
                let near = (bpm * 100.).round() / 100.;
                if (bpm - near).abs() > 1e-4 {
                    p.value = auto::song::norm(near);
                }
            }
        }
        points.retain(|p| p.at <= MAX_FRAMES);
    }
    /// Store other points for some curves as one step to undo.
    pub(in crate::studio) fn strand_apply(
        &mut self,
        label: &str,
        key: Option<Key>,
        edits: Edits,
    ) -> Result<bool> {
        self.strand_apply_with(label, key, edits, |_| Ok(()))
    }
    /// The same with an edit of automation clips in the same step.
    pub(in crate::studio) fn strand_apply_with(
        &mut self,
        label: &str,
        key: Option<Key>,
        mut edits: Edits,
        clips: impl FnOnce(&mut Session) -> Result<()>,
    ) -> Result<bool> {
        self.editable()?;
        self.finish_write();
        for (owner, param, points) in &mut edits {
            self.strand_fit(*owner, param, points);
        }
        edits.retain(|e| *self.strand_points(e.0, &e.1) != e.2[..]);
        let tempo = |e: &(Owner, Param, Vec<Point>)| e.1 == Param::Tempo;
        if edits.iter().any(tempo) {
            ensure!(edits.len() == 1, "Change the tempo on its own");
            let edit = edits.remove(0);
            return self.tempo_curve(key.map(tempo_key), &edit.2);
        }
        let s = &self.now.session;
        let new = edits
            .iter()
            .any(|(o, p, _)| auto::points(s, *o, p).is_none());
        let base = self.now.clone();
        for (owner, param, points) in &edits {
            let done = auto::store(&mut self.now.session, *owner, param, points.clone());
            if let Err(e) = done {
                self.now = base;
                return Err(e);
            }
        }
        if let Err(e) = clips(&mut self.now.session) {
            self.now = base;
            return Err(e);
        }
        if edits.is_empty() && !self.blocks_differ(&base.session) {
            self.now = base;
            return Ok(false);
        }
        let more = self.now.session.lanes_unlike(&base.session);
        let gone = |c: &(Owner, Param)| auto::points(&base.session, c.0, &c.1).is_none();
        let new = new || more.iter().any(gone);
        let all = edits.iter().map(|e| (e.0, &e.1));
        let all = all.chain(more.iter().map(|c| (c.0, &c.1)));
        self.strand_commit(label, key, base.clone(), all, new)?;
        self.blocks_tidy();
        Ok(true)
    }
    /// The end of an edit: a step to undo, and playback has it.
    pub(super) fn strand_commit<'a>(
        &mut self,
        label: &str,
        key: Option<Key>,
        base: Revision,
        curves: impl Iterator<Item = (Owner, &'a Param)>,
        new: bool,
    ) -> Result<()> {
        let curves: Vec<_> = curves.collect();
        for (owner, param) in &curves {
            self.lane_begun(&base.session, *owner, param);
        }
        let step = &self.arrange.strands.step;
        let goes_on = step.as_ref().is_some_and(|(id, k, at)| {
            Some(*k) == key && *id == self.now.id && at.elapsed() < RECENT
        });
        if !goes_on || self.saved == self.now.id || self.busy() {
            self.saying = Some(label.into());
            self.commit_step(base);
            self.saying = None;
        }
        self.arrange.strands.step = key.map(|k| (self.now.id, k, Instant::now()));
        if new {
            // The engine has to know a curve before it can follow it.
            return self.rebuild();
        }
        for (owner, param) in curves {
            self.strand_play(owner, param);
        }
        Ok(())
    }

    // ---------------------------------------------------------- what is meant

    pub(super) fn strand_lane(&self) -> Result<Place> {
        let l = &self.arrange.strands;
        l.at.clone().filter(|_| l.focus).context(NO_LANE)
    }
    /// The place of a curve among those on show, from top to bottom.
    fn strand_order(&self, owner: Owner, param: &Param) -> usize {
        let seen = &self.arrange.strands.seen;
        let mine = |s: &Seen| s.place.is(owner, param);
        seen.iter().position(mine).unwrap_or(usize::MAX)
    }
    pub(super) fn strand_goal(&self) -> Result<Aim> {
        let l = &self.arrange.strands;
        if let Some(span) = l.mark {
            let mut all = l.marked.clone();
            all.sort_by_key(|m| self.strand_order(m.0, &m.1));
            return Ok(Aim::Time(span, all));
        }
        ensure!(!l.chosen.is_empty(), NO_AIM);
        let mut all = l.chosen.clone();
        all.sort_by_key(|c| self.strand_order(c.owner, &c.param));
        Ok(Aim::Points(all))
    }
    /// Change values or the order in time, over marked time or for selected
    /// points. `edit` may differ with the number of steps of a setting.
    pub(super) fn strand_alter(
        &mut self,
        label: &str,
        key: Option<Key>,
        edit: impl Fn(u32) -> Edit,
    ) -> Result<()> {
        let aim = self.strand_goal()?;
        let mut edits: Edits = vec![];
        let mut keep = vec![];
        match &aim {
            Aim::Time(span, all) => {
                for (owner, param) in all {
                    let points = self.strand_points(*owner, param);
                    if points.is_empty() {
                        continue;
                    }
                    let scale = self.strand_scale(*owner, param);
                    let edit = edit(self.strand_steps(*owner, param));
                    let out = within(&points, *span, edit, |v| land(scale, v));
                    edits.push((*owner, param.clone(), out));
                }
            }
            Aim::Points(all) => {
                for c in all {
                    let points = self.strand_points(c.owner, &c.param);
                    let scale = self.strand_scale(c.owner, &c.param);
                    let edit = edit(self.strand_steps(c.owner, &c.param));
                    let span = (c.times[0], *c.times.last().unwrap_or(&0));
                    let out = match edit {
                        // These are about everything on the way.
                        Edit::Reverse | Edit::Thin(_) => {
                            ensure!(span.0 < span.1, "Select two points or mark time first");
                            within(&points, span, edit, |v| land(scale, v))
                        }
                        _ => {
                            let picked = points
                                .iter()
                                .filter(|p| c.times.binary_search(&p.at).is_ok())
                                .copied();
                            let picked: Vec<Point> = picked.collect();
                            let new = edit.apply(&picked, span, |v| land(scale, v));
                            let find = |p: &Point| {
                                let i = new.binary_search_by_key(&p.at, |n| n.at);
                                i.map_or(*p, |i| new[i])
                            };
                            points.iter().map(find).collect()
                        }
                    };
                    let inside = |p: &&Point| p.at >= span.0 && p.at <= span.1;
                    let times = match edit {
                        Edit::Reverse | Edit::Thin(_) => {
                            out.iter().filter(inside).map(|p| p.at).collect()
                        }
                        _ => c.times.clone(),
                    };
                    keep.push(Chosen { times, ..c.clone() });
                    edits.push((c.owner, c.param.clone(), out));
                }
            }
        }
        ensure!(!edits.is_empty(), NO_CURVE);
        let tempo = edits.iter().any(|e| e.1 == Param::Tempo);
        let done = self.strand_apply(label, key, edits)?;
        if matches!(aim, Aim::Points(_)) {
            self.strand_chosen(keep, tempo && done);
        }
        self.strand_say();
        Ok(())
    }
    /// Points that an edit has just put somewhere are selected.
    pub(super) fn strand_chosen(&mut self, all: Vec<Chosen>, tempo: bool) {
        let mut out = vec![];
        for c in all {
            let times = match c.param == Param::Tempo && tempo {
                true => {
                    // It moved everything along with its beats.
                    self.tempo_pick(c.times);
                    std::mem::take(&mut self.envelope.selected)
                }
                false => c.times,
            };
            out.push(Chosen { times, ..c });
        }
        out.retain(|c| !c.times.is_empty());
        self.arrange.strands.chosen = out;
    }
    /// Curves over marked time with other points, as `f` makes them.
    fn strand_over(
        &mut self,
        label: &str,
        f: impl Fn(&Self, Owner, &Param, &[Point]) -> Vec<Point>,
        bare: bool,
    ) -> Result<bool> {
        let l = &self.arrange.strands;
        ensure!(l.mark.is_some(), NO_MARK);
        let mut edits = vec![];
        for (owner, param) in &l.marked {
            let points = self.strand_points(*owner, param);
            if bare || !points.is_empty() {
                edits.push((*owner, param.clone(), f(self, *owner, param, &points)));
            }
        }
        ensure!(!edits.is_empty(), NO_CURVE);
        self.strand_apply(label, None, edits)
    }

    // ------------------------------------------------------------------ keys

    /// The frame a grid step before or after another one.
    pub(super) fn strand_step(&self, at: u64, d: i32, fine: bool) -> u64 {
        if fine {
            let by = i64::from(d) * RATE as i64 / 1000;
            return (at as i64 + by).clamp(0, MAX_FRAMES as i64) as u64;
        }
        self.snap_line(at, d)
    }
    /// Move a selection or marked time so that its first frame is elsewhere.
    fn strand_slide(&mut self, key: Key, d: i32, fine: bool) -> Result<()> {
        match self.strand_goal()? {
            Aim::Time((a, b), all) => {
                let to = self.strand_step(a, d, fine);
                ensure!(to != a, AT_START);
                let dt = to as i64 - a as i64;
                let mut edits = vec![];
                for (owner, param) in all {
                    let points = self.strand_points(owner, &param);
                    if points.is_empty() {
                        continue;
                    }
                    let inner = lift(&points, (a, b));
                    // What it leaves behind stays where the curve was before.
                    let clean = session::lanes::rest(&points, (a, b.max(a + 1) - 1));
                    edits.push((owner, param, put(&clean, to, b - a, &inner)));
                }
                ensure!(!edits.is_empty(), NO_CURVE);
                let at = |x: u64| (x as i64 + dt) as u64;
                self.strand_apply("Move automation", Some(key), edits)?;
                self.arrange.strands.mark = Some((at(a), at(b)));
            }
            Aim::Points(all) => {
                let first = all.iter().map(|c| c.times[0]).min().unwrap_or(0);
                let to = self.strand_step(first, d, fine);
                ensure!(to != first, AT_START);
                let dt = to as i64 - first as i64;
                self.strand_moved_points("Move points", Some(key), all, |_, p| Point {
                    at: (p.at as i64 + dt).clamp(0, MAX_FRAMES as i64) as u64,
                    ..*p
                })?;
            }
        }
        self.strand_say();
        Ok(())
    }
    /// Selected points of several curves in other places.
    fn strand_moved_points(
        &mut self,
        label: &str,
        key: Option<Key>,
        all: Vec<Chosen>,
        f: impl Fn(&Chosen, &Point) -> Point,
    ) -> Result<()> {
        let (mut edits, mut keep) = (vec![], vec![]);
        let mut tempo = false;
        for c in all {
            let points = self.strand_points(c.owner, &c.param);
            // The tempo at the start has nowhere to go.
            let still = c.param == Param::Tempo;
            tempo |= still;
            let (out, times) = swapped(&points, &c.times, |p| match still && p.at == 0 {
                true => Point { at: 0, ..f(&c, p) },
                false => f(&c, p),
            });
            edits.push((c.owner, c.param.clone(), out));
            keep.push(Chosen { times, ..c });
        }
        let done = self.strand_apply(label, key, edits)?;
        self.strand_chosen(keep, tempo && done);
        Ok(())
    }
    pub fn strand_key(&mut self, k: Key) -> Result<()> {
        self.release()?;
        let place = self.strand_lane()?;
        let (owner, param) = (place.owner, place.param.clone());
        let pencil = self.arrange.strands.pen.filter(|_| {
            self.strand_hand_tool() == Tool::Pencil && self.arrange.strands.mark.is_none()
        });
        match k {
            Key::Step(d) | Key::Extend(d) if pencil.is_some() => {
                return self.strand_pen(place, k, d, matches!(k, Key::Extend(_)))
            }
            Key::Raise(d) | Key::RaiseFine(d) if pencil.is_some() => {
                let scale = self.strand_scale(owner, &param);
                let by = match (scale.map_or(0, |s| s.steps()), k) {
                    (0, Key::Raise(_)) => 0.02,
                    (0, _) => 0.002,
                    (n, _) => 1. / n as f32,
                };
                if let Some(p) = &mut self.arrange.strands.pen {
                    p.1 = land(scale, p.1 + d as f32 * by);
                    let v = p.1;
                    self.status = said!("Pen at {strand_value}", strand_value = self.strand_value(owner, &param, v));
                }
            }
            Key::Step(d) | Key::Extend(d) => {
                let more = matches!(k, Key::Extend(_));
                if let Some((a, b)) = self.arrange.strands.mark {
                    // Marked time moves on, or its end does.
                    let (a, b) = match more {
                        true => (a, self.strand_step(b, d, false)),
                        false => {
                            let to = self.strand_step(a, d, false);
                            (to, (b + to).saturating_sub(a).min(MAX_FRAMES))
                        }
                    };
                    ensure!(a < b, "Marked time needs some length");
                    self.arrange.strands.mark = Some((a, b));
                    self.show_frame(if more { b } else { a });
                    self.strand_say();
                    return Ok(());
                }
                self.strand_walk(owner, &param, d, more)?;
            }
            Key::Raise(d) | Key::RaiseFine(d) => {
                let fine = matches!(k, Key::RaiseFine(_));
                if self.arrange.strands.mark.is_none() && param == Param::Tempo {
                    return self.strand_faster(k, d, fine);
                }
                let by = if fine { 0.001 } else { 0.01 };
                return self.strand_alter("Shift automation", Some(k), |n| {
                    Edit::Shift(match n {
                        0 => d as f32 * by,
                        n => d as f32 / n as f32,
                    })
                });
            }
            Key::Shift(d) => return self.strand_slide(k, d, false),
            Key::ShiftFine(d) => return self.strand_slide(k, d, true),
            Key::Scale(d) => {
                let by = if d > 0 { 1.1 } else { 1. / 1.1 };
                let anchor = self.arrange.strands.anchor;
                self.strand_alter("Scale automation", Some(k), |_| Edit::Scale(anchor, by))?;
                let name = lang::lower(anchor.name());
                self.status = said!("Values at {by:.0}% around the {name}", by = by * 100., name);
            }
            Key::Tilt(d) | Key::Lean(d) => {
                let from_end = matches!(k, Key::Lean(_));
                let by = d as f32 * 0.02;
                return self
                    .strand_alter("Tilt automation", Some(k), |_| Edit::Tilt { by, from_end });
            }
            Key::Stretch(d) => return self.strand_stretch(k, d),
            Key::Bend(d) => {
                self.strand_shapes("Bend automation", Some(k), |s| s.turn(d as f32 * 0.05))?
            }
            Key::Shape(d) => {
                let mut to = None;
                let n = SHAPES.len() as i32;
                let lines = if param == Param::Tempo { 2 } else { n };
                self.strand_shapes("Shape of automation", None, |s| {
                    let next = |s| (shape_place(s) as i32 + d).rem_euclid(lines) as usize;
                    // All of them follow the first.
                    *to.get_or_insert_with(|| SHAPES[next(s)])
                })?;
            }
            Key::Insert => {
                let at = self.cursor.min(self.now.session.end());
                self.strand_insert(owner, &param, at, None)?;
            }
            Key::Delete => match self.strand_goal()? {
                Aim::Time(span, _) => {
                    let gone = |_: &Self, _, _: &Param, p: &[Point]| draw::erase(p, span);
                    self.strand_over("Erase automation", gone, false)?;
                    self.status = say("Points in the marked time erased   •   Ctrl+Z to undo").into();
                }
                Aim::Points(all) => {
                    let mut edits = vec![];
                    let n: usize = all.iter().map(|c| c.times.len()).sum();
                    for c in all {
                        let mut left = self.strand_points(c.owner, &c.param).into_owned();
                        left.retain(|p| c.times.binary_search(&p.at).is_err());
                        edits.push((c.owner, c.param, left));
                    }
                    self.strand_apply("Delete points", None, edits)?;
                    self.arrange.strands.chosen.clear();
                    let n = arrange::count(n, "point");
                    self.status = said!("{n} removed   •   Ctrl+Z to undo", n);
                }
            },
            Key::All => {
                let points = self.strand_points(owner, &param);
                let times: Vec<u64> = points.iter().map(|p| p.at).collect();
                ensure!(!times.is_empty(), NO_POINTS);
                self.arrange.strands.drop_marks();
                self.arrange.strands.put(owner, &param, times);
                self.strand_say();
            }
            Key::Copy => self.strand_copy()?,
            Key::Cut => {
                self.editable()?;
                self.strand_copy()?;
                self.strand_key(Key::Delete)?;
                self.status = say("Automation cut   •   Ctrl+V puts it at the playhead").into();
            }
            Key::Paste => self.strand_paste(&place)?,
            Key::Duplicate => return self.strand_again(1),
            Key::Reverse => {
                return self.strand_alter("Reverse automation", None, |_| Edit::Reverse)
            }
            Key::Mirror => return self.strand_alter("Mirror automation", None, |_| Edit::Mirror),
            Key::Range(d) => return self.strand_range_step(d),
            Key::NoRange => return self.strand_range_clear(),
            Key::Dice => return self.strand_dice(),
            Key::Thin => {
                let count = |a: &Self| -> usize {
                    let l = &a.arrange.strands;
                    let marked = l.marked.iter().map(|m| (m.0, &m.1));
                    let all = marked.chain(l.chosen.iter().map(|c| (c.owner, &c.param)));
                    all.map(|(o, p)| a.strand_points(o, p).len()).sum()
                };
                let (before, close) = (count(self), self.arrange.strands.close);
                self.strand_alter("Thin automation", None, |_| Edit::Thin(close))?;
                let n = before.saturating_sub(count(self));
                self.status = said!("{what} fewer", what = arrange::count(n, "point"));
            }
            Key::Mark => self.strand_mark_here(&place)?,
            Key::Reach(d) => self.strand_reach_lane(&place, d)?,
            Key::Use => return self.strand_use(place),
            Key::Lane(d) if place.cell => return self.row_step(d),
            Key::Lane(d) => {
                let at = self.arrange.strands.here().context(NO_LANE)?;
                let to = self.arrange.strands.beside(at, d).context(match d > 0 {
                    true => "No lane below this one",
                    false => "No lane above this one",
                })?;
                let to = to.place.clone();
                self.strand_select(to.owner);
                self.strand_give(to);
                self.strand_reveal();
                self.strand_say();
            }
            Key::Order(d) => return self.strand_shift(&place, d),
            Key::Size(d) => return self.strand_size(&place, d),
            Key::Fold => return self.strand_fold(&place),
            Key::Kind(d) => return self.strand_kind_step(&place, d),
            Key::Close => return self.strand_close(&place),
            Key::Block(d) => return self.blocks_key(&place, d),
            Key::Escape => {
                let l = &mut self.arrange.strands;
                if l.pen.is_some() || l.mark.is_some() || !l.chosen.is_empty() {
                    l.drop_marks();
                    self.status = say("Nothing selected").into();
                } else {
                    self.strand_leave()?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn strand_leave(&mut self) -> Result<()> {
        let l = &mut self.arrange.strands;
        l.focus = false;
        l.drop_marks();
        self.status = match l.at.as_ref().is_some_and(|p| p.cell) {
            true => "The keys belong to the strips again",
            false => "The keys belong to the arrangement again",
        }
        .into();
        Ok(())
    }
    /// The next point from the one that is selected, or from the playhead.
    fn strand_walk(&mut self, owner: Owner, param: &Param, d: i32, more: bool) -> Result<()> {
        let points = self.strand_points(owner, param);
        ensure!(!points.is_empty(), NO_POINTS);
        let l = &self.arrange.strands;
        let mut times = l.times(owner, param).to_vec();
        let fresh = times.is_empty();
        let from = match (fresh, d > 0) {
            (true, _) => self.cursor,
            (_, true) => times[times.len() - 1],
            (_, false) => times[0],
        };
        let next = match d > 0 {
            true => points.iter().find(|p| p.at > from || fresh && p.at == from),
            false => points
                .iter()
                .rfind(|p| p.at < from || fresh && p.at == from),
        };
        let end = if d > 0 { points.last() } else { points.first() };
        let at = next.or(end).map_or(0, |p| p.at);
        if !more {
            times.clear();
        }
        times.push(at);
        if !more {
            self.arrange.strands.chosen.clear();
        }
        self.arrange.strands.put(owner, param, times);
        self.show_frame(at);
        self.strand_say();
        Ok(())
    }
    /// Beats per minute rather than parts of the range.
    fn strand_faster(&mut self, k: Key, d: i32, fine: bool) -> Result<()> {
        let times = self.arrange.strands.times(Owner::PROJECT, &Param::Tempo);
        let times = times.to_vec();
        ensure!(!times.is_empty(), NO_AIM);
        let by = f64::from(d) * if fine { 0.01 } else { 1. };
        let points = self.tempo_raised(&self.tempo_points(), &times, by);
        let edits = vec![(Owner::PROJECT, Param::Tempo, points)];
        let done = self.strand_apply("Tempo", Some(k), edits)?;
        let keep = Chosen {
            owner: Owner::PROJECT,
            param: Param::Tempo,
            times,
        };
        self.strand_chosen(vec![keep], done);
        self.strand_say();
        Ok(())
    }
    /// Add a point to a curve, on it or at a value, and select it.
    pub(super) fn strand_insert(
        &mut self,
        owner: Owner,
        param: &Param,
        at: u64,
        value: Option<f32>,
    ) -> Result<()> {
        let rest = self.strand_rest(owner, param);
        let mut all = self.strand_points(owner, param).into_owned();
        let i = match auto::cut(&mut all, at) {
            Some(i) => i,
            None => {
                all.push(Point::new(at, rest, auto::Shape::Linear));
                0
            }
        };
        if let Some(v) = value {
            all[i].value = v;
        }
        self.arrange.strands.drop_marks();
        let edits = vec![(owner, param.clone(), all)];
        let done = self.strand_apply("Add a point", None, edits)?;
        let keep = Chosen {
            owner,
            param: param.clone(),
            times: vec![at],
        };
        self.strand_chosen(vec![keep], done && *param == Param::Tempo);
        self.strand_say();
        Ok(())
    }
    /// Points whose way to the next one is meant.
    fn strand_ways(&self, owner: Owner, param: &Param) -> Vec<u64> {
        let l = &self.arrange.strands;
        let points = self.strand_points(owner, param);
        if let Some((a, b)) = l.mark.filter(|_| l.marks(owner, param)) {
            let inside = points.iter().filter(|p| p.at < b);
            let mut all: Vec<u64> = inside.map(|p| p.at).collect();
            // The one that leads into the marked time counts as well.
            let first = all.partition_point(|t| *t <= a).max(1) - 1;
            return all.split_off(first.min(all.len()));
        }
        let times = l.times(owner, param);
        match (times, &points[..]) {
            // The last point alone stands for the way that leads to it.
            ([at], [.., before, last]) if *at == last.at => vec![before.at],
            _ => times.to_vec(),
        }
    }
    fn strand_shapes(
        &mut self,
        label: &str,
        key: Option<Key>,
        mut f: impl FnMut(auto::Shape) -> auto::Shape,
    ) -> Result<()> {
        let curves: Vec<(Owner, Param)> = match self.strand_goal()? {
            Aim::Time(_, all) => all,
            Aim::Points(all) => all.into_iter().map(|c| (c.owner, c.param)).collect(),
        };
        let mut edits = vec![];
        let mut said = None;
        for (owner, param) in curves {
            if self.strand_steps(owner, &param) > 0 {
                continue;
            }
            let ways = self.strand_ways(owner, &param);
            let mut all = self.strand_points(owner, &param).into_owned();
            for p in all.iter_mut() {
                if ways.binary_search(&p.at).is_ok() {
                    p.shape = f(p.shape);
                    said.get_or_insert(p.shape);
                }
            }
            edits.push((owner, param, all));
        }
        ensure!(!edits.is_empty(), STEPS);
        let tempo = edits.iter().any(|e| e.1 == Param::Tempo);
        ensure!(!tempo || key.is_none(), TEMPO_LINES);
        self.strand_apply(label, key, edits)?;
        if let Some(s) = said {
            self.status = match s.amount() {
                0. => say(shape_name(s)).into(),
                by => said!("{shape_name} {by:.0}%", shape_name = shape_name(s), by = by.abs() * 100.),
            };
        }
        Ok(())
    }
    fn strand_stretch(&mut self, k: Key, d: i32) -> Result<()> {
        match self.strand_goal()? {
            Aim::Time((a, b), all) => {
                let to = self.strand_step(b, d, false);
                ensure!(to > a, SHORT);
                let mut edits = vec![];
                for (owner, param) in all {
                    let points = self.strand_points(owner, &param);
                    if !points.is_empty() {
                        edits.push((owner, param, pull(&points, (a, b), to)));
                    }
                }
                ensure!(!edits.is_empty(), NO_CURVE);
                self.strand_apply("Stretch automation", Some(k), edits)?;
                self.arrange.strands.mark = Some((a, to));
                self.strand_say();
            }
            Aim::Points(all) => {
                let by = if d > 0 { 1.1 } else { 1. / 1.1 };
                let first = all.iter().map(|c| c.times[0]).min().unwrap_or(0);
                let n: usize = all.iter().map(|c| c.times.len()).sum();
                ensure!(n > 1, "Select two or more points first");
                self.strand_moved_points("Stretch automation", Some(k), all, |_, p| Point {
                    at: (first + ((p.at - first) as f64 * by).round() as u64).min(MAX_FRAMES),
                    ..*p
                })?;
                self.status = said!("Times stretched to {by:.0}%", by = by * 100.);
            }
        }
        Ok(())
    }

    // ----------------------------------------------------------- marked time

    /// Mark the time of the selected points, or the bar at the playhead.
    fn strand_mark_here(&mut self, place: &Place) -> Result<()> {
        if self.arrange.strands.mark.is_some() {
            self.arrange.strands.drop_marks();
            self.status = say("No time marked").into();
            return Ok(());
        }
        let chosen = std::mem::take(&mut self.arrange.strands.chosen);
        let first = chosen.iter().map(|c| c.times[0]).min();
        let last = chosen.iter().filter_map(|c| c.times.last().copied()).max();
        let (span, marked) = match (first, last) {
            (Some(a), Some(b)) if a < b => {
                let all = chosen.into_iter().map(|c| (c.owner, c.param));
                ((a, b), all.collect())
            }
            _ => {
                let at = first.unwrap_or(self.cursor);
                let map = self.now.session.sections();
                let from = tempo::last_line(&map, at, session::tempo::Section::measure);
                let bar = tempo::at(&map, from).measure();
                let to = tempo::frame(&map, tempo::beat(&map, from as f64) + bar);
                let own = (place.owner, place.param.clone());
                ((from, to.max(from + 1)), vec![own])
            }
        };
        let l = &mut self.arrange.strands;
        (l.mark, l.marked) = (Some(span), marked);
        self.strand_say();
        Ok(())
    }
    /// Mark time from one frame to another, in this lane or in all in view.
    pub(in crate::studio) fn strand_mark_between(
        &mut self,
        span: (u64, u64),
        all: bool,
    ) -> Result<()> {
        let place = self.strand_lane()?;
        let tempo = place.param == Param::Tempo;
        let mut marked = vec![(place.owner, place.param)];
        let seen = self.arrange.strands.seen.iter();
        for s in seen.filter(|s| all && !s.folded && s.place.cell == place.cell) {
            let one = (s.place.owner, s.place.param.clone());
            if (one.1 == Param::Tempo) == tempo && !marked.contains(&one) {
                marked.push(one);
            }
        }
        self.arrange.unmark();
        let l = &mut self.arrange.strands;
        l.drop_marks();
        (l.mark, l.marked) = (Some(span), marked);
        self.strand_say();
        Ok(())
    }
    /// Select points of the lane with the keys, and nothing else.
    pub(in crate::studio) fn strand_select_points(&mut self, times: Vec<u64>) {
        if let Some(p) = self.arrange.strands.at.clone() {
            let l = &mut self.arrange.strands;
            l.drop_marks();
            l.put(p.owner, &p.param, times);
        }
    }
    /// Points of open lanes that hold what comes near, all but those that are
    /// being moved.
    pub(in crate::studio) fn strand_hold_on(
        &self,
        (from, to): (f64, f64),
        see: &mut impl FnMut(u64),
    ) {
        let l = &self.arrange.strands;
        let moves = l.held.is_some() && !matches!(l.how(), Some(How::Mark(_) | How::MarkAll(_)));
        let cell = l.at.as_ref().is_some_and(|p| p.cell);
        for s in l.seen.iter().filter(|s| !s.folded && (cell || !s.place.cell)) {
            let (owner, param) = (s.place.owner, &s.place.param);
            // What moves now is not what it moves to.
            if moves && l.held.as_ref().is_some_and(|h| h.has(owner, param)) {
                continue;
            }
            let points = self.strand_points(owner, param);
            let i = points.partition_point(|p| (p.at as f64) < from);
            let near = points[i..].iter().take_while(|p| p.at as f64 <= to);
            near.for_each(|p| see(p.at));
        }
    }
    /// Select a point, or add it to those that are.
    pub(in crate::studio) fn strand_pick(&mut self, place: &Place, at: u64, more: bool) {
        let l = &mut self.arrange.strands;
        let mut times = l.times(place.owner, &place.param).to_vec();
        if !more {
            l.drop_marks();
            times.clear();
        }
        times.push(at);
        l.put(place.owner, &place.param, times);
        self.show_frame(at);
        self.strand_say();
    }
    /// The knife from the keys: a point at the playhead or at both ends of the
    /// marked time, or at every line of the grid in there.
    pub(in crate::studio) fn strand_cut_here(&mut self, every: bool) -> Result<()> {
        let place = self.strand_lane()?;
        let l = &self.arrange.strands;
        let own = vec![(place.owner, place.param.clone())];
        let (mark, curves) = match l.mark {
            Some(m) => (Some(m), l.marked.clone()),
            None => (None, own),
        };
        let all: Edits = curves
            .into_iter()
            .map(|(o, p)| {
                let points = self.strand_points(o, &p).into_owned();
                (o, p, points)
            })
            .collect();
        let (clips, all): (Vec<_>, Vec<_>) = all.into_iter().partition(|e| self.blocky_lane(e.0, &e.1));
        let at = self.cursor.min(self.now.session.end());
        let times = match (mark, every) {
            (Some(span), true) => self.strand_lines(span, span.0, true),
            (Some((a, b)), false) => vec![a, b],
            (None, true) => bail!(NO_MARK),
            (None, false) => vec![at],
        };
        let edits = match (mark, every) {
            (Some(span), true) => self.strand_cuts(all, span, span.0, true),
            _ => times.iter().fold(all, |all, at| {
                self.strand_cuts(all, (*at, *at), *at, false)
            }),
        };
        if edits.is_empty() {
            return self.blocks_cut(clips.into_iter().map(|e| (e.0, e.1)).collect(), &times);
        }
        let done = self.strand_apply_with("Add points on the line", None, edits, |s| {
            clips.iter().try_for_each(|(o, p, _)| s.cut_blocks(*o, p, &times).map(drop))
        })?;
        self.status = match done {
            true => "The line is as it was, with more points   •   Ctrl+Z to undo",
            false => "There are points already",
        }
        .into();
        Ok(())
    }
    fn strand_reach_lane(&mut self, place: &Place, d: i32) -> Result<()> {
        if self.arrange.strands.mark.is_none() {
            self.strand_mark_here(place)?;
        }
        let at = self.arrange.strands.here().context(NO_LANE)?;
        let next = self.arrange.strands.beside(at, d);
        let next = next.context("No other lane there")?;
        let next = next.place.clone();
        ensure!(
            next.param != Param::Tempo && place.param != Param::Tempo,
            "Change the tempo on its own"
        );
        let own = (next.owner, next.param.clone());
        let l = &mut self.arrange.strands;
        match l.marked.contains(&own) {
            // Back over the last one leaves that out again.
            true => l.marked.retain(|m| !place.is(m.0, &m.1)),
            false => l.marked.push(own),
        }
        l.at = Some(next);
        self.strand_reveal();
        self.strand_say();
        Ok(())
    }

    // -------------------------------------------------------- copy and paste

    fn strand_copy(&mut self) -> Result<()> {
        let mut pieces = vec![];
        let words = match self.strand_goal()? {
            Aim::Time((a, b), all) => {
                for (owner, param) in all {
                    let points = self.strand_points(owner, &param);
                    // A setting without a curve is copied as it stands.
                    let own = [Point::new(
                        a,
                        self.strand_rest(owner, &param),
                        auto::Shape::Linear,
                    )];
                    let points = if points.is_empty() { &own } else { &points[..] };
                    pieces.push(Piece {
                        len: b - a,
                        points: lift(points, (a, b)),
                    });
                }
                told!("{what:.2} s of automation", what = (b - a) as f64 / RATE as f64)
            }
            Aim::Points(all) => {
                let first = all.iter().map(|c| c.times[0]).min().unwrap_or(0);
                let mut n = 0;
                for c in all {
                    let points = self.strand_points(c.owner, &c.param);
                    let picked = points
                        .iter()
                        .filter(|p| c.times.binary_search(&p.at).is_ok());
                    let points: Vec<Point> = picked
                        .map(|p| Point {
                            at: p.at - first,
                            ..*p
                        })
                        .collect();
                    n += points.len();
                    pieces.push(Piece { len: 0, points });
                }
                arrange::count(n, "point")
            }
        };
        self.arrange.strands.copied = pieces;
        self.status = said!("{words} copied   •   Ctrl+V puts it at the playhead", words);
        Ok(())
    }
    /// Put copied curves at the playhead: the first into this lane, others into
    /// the lanes below. Values go from range to range.
    fn strand_paste(&mut self, place: &Place) -> Result<()> {
        let pieces = self.arrange.strands.copied.clone();
        ensure!(!pieces.is_empty(), "Copy some automation first");
        let from = self.arrange.strands.here().unwrap_or(0);
        let seen = self.arrange.strands.seen.iter().skip(from + 1);
        let more = seen.filter(|s| !s.place.cover && s.place.param != Param::Tempo);
        let more = more.filter(|s| s.place.cell == place.cell);
        let to: Vec<(Owner, Param)> = [place]
            .into_iter()
            .chain(more.map(|s| &s.place))
            .map(|p| (p.owner, p.param.clone()))
            .take(pieces.len())
            .collect();
        let left = pieces.len() - to.len();
        let at = self.cursor;
        let (mut edits, mut keep) = (vec![], vec![]);
        for (piece, (owner, param)) in pieces.iter().zip(&to) {
            let old = self.strand_points(*owner, param);
            let out = match piece.len {
                0 => {
                    let end = at + piece.points.last().map_or(0, |p| p.at);
                    let new: Vec<Point> = piece
                        .points
                        .iter()
                        .filter(|p| at + p.at <= MAX_FRAMES)
                        .map(|p| Point {
                            at: at + p.at,
                            ..*p
                        })
                        .collect();
                    let from = new.first().map_or(at, |p| p.at);
                    keep.push(Chosen {
                        owner: *owner,
                        param: param.clone(),
                        times: new.iter().map(|p| p.at).collect(),
                    });
                    // What was under it gives way.
                    let mut all = draw::erase(&old, (from, end));
                    all.extend(new);
                    all.sort_by_key(|p| p.at);
                    all
                }
                len => put(&old, at, len, &piece.points),
            };
            edits.push((*owner, param.clone(), out));
        }
        let tempo = edits.iter().any(|e| e.1 == Param::Tempo);
        let done = self.strand_apply("Paste automation", None, edits)?;
        let len = pieces[0].len;
        self.arrange.strands.drop_marks();
        if len > 0 {
            let l = &mut self.arrange.strands;
            (l.mark, l.marked) = (Some((at, (at + len).min(MAX_FRAMES))), to);
        } else {
            self.strand_chosen(keep, tempo && done);
        }
        self.strand_say();
        if left > 0 {
            let n = arrange::count(left, "curve");
            self.status = said!("No lane below for {n}. Open more lanes and paste again", n);
        }
        Ok(())
    }
    /// Repeat marked time, or what is between selected points, after itself.
    pub(super) fn strand_again(&mut self, times: u32) -> Result<()> {
        ensure!(
            (1..=MOST).contains(&times),
            "Type a number from 1 to {MOST}",
            MOST);
        let label = match times {
            1 => "Duplicate automation",
            _ => "Repeat automation",
        };
        match self.strand_goal()? {
            Aim::Time((a, b), _) => {
                let row = |_: &Self, _, _: &Param, p: &[Point]| again(p, (a, b), times);
                self.strand_over(label, row, false)?;
                let by = (b - a) * u64::from(times);
                let (a, b) = ((a + by).min(MAX_FRAMES - 1), (b + by).min(MAX_FRAMES));
                self.arrange.strands.mark = Some((a, b));
            }
            Aim::Points(all) => {
                let first = all.iter().map(|c| c.times[0]).min().unwrap_or(0);
                let last = all.iter().filter_map(|c| c.times.last()).max();
                let last = last.copied().unwrap_or(first);
                ensure!(first < last, "Select two points or mark time first");
                let mut edits = vec![];
                for c in &all {
                    let points = self.strand_points(c.owner, &c.param);
                    let out = again(&points, (first, last), times);
                    edits.push((c.owner, c.param.clone(), out));
                }
                self.strand_apply(label, None, edits)?;
            }
        }
        self.strand_say();
        Ok(())
    }

    // ------------------------------------------------------------- the tools

    /// What the tool in hand does in a lane, or that of the gesture under way.
    pub fn strand_hand_tool(&self) -> Tool {
        match self.tool_in_lane() {
            // Those have nothing to do in a lane.
            Hand::Pointer | Hand::Audition | Hand::Spray => Tool::Point,
            Hand::Time => Tool::Range,
            Hand::Pencil => self.arrange.strands.draws,
            Hand::Knife => Tool::Knife,
            Hand::Eraser => Tool::Erase,
        }
    }
    /// Take a tool in hand, for clips as well. The pencil keeps its way of
    /// drawing until another one is chosen.
    pub fn strand_tool(&mut self, tool: Tool) {
        if tool.hand() == Hand::Pencil {
            self.arrange.strands.draws = tool;
        }
        if let Err(e) = self.tool_pick(Editor::Lane, tool.hand()) {
            self.status = said!("{e:#}", e);
        }
    }
    pub(in crate::studio) fn strand_tool_step(&mut self, d: i32) {
        let now = self.strand_hand_tool() as i32;
        let n = Tool::ALL.len() as i32;
        self.strand_tool(Tool::ALL[(now + d).rem_euclid(n) as usize]);
    }
    /// Lowest and highest value of a repeated shape.
    pub(super) fn strand_depth(&self) -> (f32, f32) {
        let l = &self.arrange.strands;
        match l.anchor {
            Anchor::Middle => (0.5 - l.depth / 2., 0.5 + l.depth / 2.),
            Anchor::Top => (1. - l.depth, 1.),
            Anchor::Bottom => (0., l.depth),
        }
    }
    /// A repeated shape over a stretch, laid into a curve.
    pub(super) fn strand_wave(
        &self,
        points: &[Point],
        span: (u64, u64),
        reach: (f32, f32),
    ) -> Vec<Point> {
        let l = &self.arrange.strands;
        let map = self.now.session.sections();
        let next = |at: u64| {
            let beat = tempo::beat(&map, at as f64);
            tempo::frame(&map, beat + l.period)
        };
        let inner = draw::wave(l.wave, span, next, reach, l.seed);
        draw::lay(points, span, inner)
    }
    /// Enter: what a tool does without the pointer.
    fn strand_use(&mut self, place: Place) -> Result<()> {
        let (owner, param) = (place.owner, place.param.clone());
        match self.strand_hand_tool() {
            Tool::Point => {
                if self.arrange.strands.times(owner, &param).is_empty() {
                    return self.strand_key(Key::Insert);
                }
                self.strand_ask(Ask::Point)
            }
            Tool::Range => self.strand_mark_here(&place),
            Tool::Pencil if self.arrange.strands.mark.is_none() => {
                if self.arrange.strands.pen.take().is_some() {
                    self.status = say("Pen lifted").into();
                    return Ok(());
                }
                let at = self.cursor.min(self.now.session.end());
                let points = self.strand_points(owner, &param);
                let v = auto::value(&points, at).unwrap_or(self.strand_rest(owner, &param));
                self.arrange.strands.chosen.clear();
                self.arrange.strands.pen = Some((at, v));
                self.status =
                    say("Pen down   •   Up and Down move it, Right draws, Enter lifts it").into();
                Ok(())
            }
            Tool::Pencil | Tool::Line => {
                let span = self.arrange.strands.mark.context(NO_MARK)?;
                let straight = |a: &Self, o, p: &Param, points: &[Point]| {
                    let v = |at| auto::value(points, at).unwrap_or(a.strand_rest(o, p));
                    let shape = auto::Shape::Linear;
                    let inner = draw::line((span.0, v(span.0)), (span.1, v(span.1)), shape);
                    draw::lay(points, span, inner)
                };
                self.strand_over("Draw a line", straight, true)?;
                self.status = say("Straight line through the marked time   •   Ctrl+Z to undo").into();
                Ok(())
            }
            Tool::Shape => {
                let span = self.arrange.strands.mark.context(NO_MARK)?;
                let reach = self.strand_depth();
                let shape = |a: &Self, _, _: &Param, p: &[Point]| a.strand_wave(p, span, reach);
                self.strand_over("Draw a shape", shape, true)?;
                let name = self.arrange.strands.wave.name();
                self.status = said!("{name} over the marked time   •   Ctrl+Z to undo", name);
                Ok(())
            }
            Tool::Knife => self.strand_cut_here(false),
            Tool::Erase => self.strand_key(Key::Delete),
        }
    }
    /// The pencil without a pointer: a grid step along at the height of the
    /// pen, or without drawing with Shift.
    fn strand_pen(&mut self, place: Place, k: Key, d: i32, dry: bool) -> Result<()> {
        let Some((at, v)) = self.arrange.strands.pen else {
            return Ok(());
        };
        let to = self.strand_step(at, d, false);
        ensure!(to != at, "The pen is at the start");
        if !dry {
            let points = self.strand_points(place.owner, &place.param);
            let from = auto::value(&points, at).unwrap_or(v);
            let mut stroke = Stroke::default();
            stroke.to(at, from);
            stroke.to(to, v);
            let steps = self.strand_steps(place.owner, &place.param) > 0;
            let inner = draw::freehand(stroke.samples(), self.arrange.strands.close, steps);
            let span = (at.min(to), at.max(to));
            let out = draw::lay(&points, span, inner);
            let edits = vec![(place.owner, place.param.clone(), out)];
            self.strand_apply("Draw automation", Some(k), edits)?;
        }
        self.arrange.strands.pen = Some((to, v));
        self.show_frame(to);
        let value = self.strand_value(place.owner, &place.param, v);
        self.status = said!("Pen at {value}   •   {strand_time}", value, strand_time = self.strand_time(to));
        Ok(())
    }
    /// A setting of the tools, or something done to marked time, by its button.
    /// `d` is -1 for the right button.
    pub fn strand_do(&mut self, what: Do, d: i32) -> Result<()> {
        let l = &mut self.arrange.strands;
        let turn = |i: usize, n: usize| (i as i32 + d).rem_euclid(n as i32) as usize;
        match what {
            Do::Wave => {
                l.wave = Wave::ALL[turn(l.wave as usize, Wave::ALL.len())];
                self.status = l.wave.name().into();
            }
            Do::Period => {
                let near = |i: &usize| ((PERIODS[*i] - l.period).abs() * 1e6) as u64;
                let at = (0..PERIODS.len()).min_by_key(near).unwrap_or(0) as i32;
                l.period = PERIODS[(at + d).clamp(0, PERIODS.len() as i32 - 1) as usize];
                self.status = said!("Once every {period_name}", period_name = period_name(l.period));
            }
            Do::Depth => {
                l.depth = ((l.depth * 20.).round() as i32 + d).clamp(1, 20) as f32 / 20.;
                self.status = said!("Depth {depth:.0}%", depth = l.depth * 100.);
            }
            Do::Seed => {
                l.seed = (l.seed as i32 + d).rem_euclid(1 << 16) as u32;
                self.status = said!("Random steps number {seed}", seed = l.seed);
            }
            Do::Close => {
                let near = |i: &usize| ((CLOSE[*i] - l.close).abs() * 1e6) as u64;
                let at = (0..CLOSE.len()).min_by_key(near).unwrap_or(0) as i32;
                l.close = CLOSE[(at + d).clamp(0, CLOSE.len() as i32 - 1) as usize];
                self.status = said!(
                    "Drawn and thinned curves stay within {close:.1}% of the range",
                    close = l.close * 100.
                );
            }
            Do::Anchor => {
                l.anchor = Anchor::ALL[turn(l.anchor as usize, Anchor::ALL.len())];
                self.status = said!("Values scale around the {anchor}", anchor = lang::lower(l.anchor.name()));
            }
            Do::Way => return self.strand_key(Key::Shape(d)),
            Do::Reverse => return self.strand_key(Key::Reverse),
            Do::Mirror => return self.strand_key(Key::Mirror),
            Do::Thin => return self.strand_key(Key::Thin),
            Do::Range => return self.strand_key(Key::Range(d)),
            Do::Dice => return self.strand_key(Key::Dice),
            Do::Again if d < 0 => return self.strand_ask(Ask::Times),
            Do::Again => return self.strand_key(Key::Duplicate),
            Do::Follow => return self.strand_carry(),
            Do::Rule => return self.strand_rule_next(d),
            Do::Block(deed) => {
                let deed = if d < 0 { deed.back() } else { deed };
                return self.strand_key(Key::Block(deed));
            }
        }
        Ok(())
    }

    // ----------------------------------------------------------------- words

    pub(super) fn strand_time(&self, at: u64) -> String {
        let (bar, beat, part) = self.now.session.section(at).spell(at);
        told!("{bar}.{beat}.{part}   {what:.3} s", bar, beat, part, what = at as f64 / RATE as f64)
    }
    /// The way after the selected points, by name.
    pub fn strand_way_name(&self, p: &Place) -> &'static str {
        let points = self.strand_points(p.owner, &p.param);
        let first = self.arrange.strands.times(p.owner, &p.param).first();
        let at = first.and_then(|t| points.binary_search_by_key(t, |q| q.at).ok());
        at.map_or("Straight", |i| shape_name(points[i].shape))
    }
    /// Name the lane and what is selected in it in the status line.
    pub(in crate::studio) fn strand_say(&mut self) {
        let Some(p) = self.arrange.strands.at.clone() else {
            return;
        };
        let (group, name) = self.strand_name(p.owner, &p.param);
        let l = &self.arrange.strands;
        if let Some((a, b)) = l.mark {
            let n = arrange::count(l.marked.len(), "lane");
            let secs = (b - a) as f64 / RATE as f64;
            self.status = said!("{secs:.2} s marked in {n}   •   {name}", secs, n, name);
            return;
        }
        let points = self.strand_points(p.owner, &p.param);
        let times = l.times(p.owner, &p.param);
        let all: usize = l.chosen.iter().map(|c| c.times.len()).sum();
        self.status = match (times, all) {
            ([at], 1) => {
                let i = points.partition_point(|q| q.at < *at);
                let point = points.get(i);
                let value = point.map_or(0., |q| q.value);
                let shape = point.map_or("", |q| shape_name(q.shape));
                let wide = match point.map_or(0., |q| q.spread()) {
                    0. => String::new(),
                    s => told!(" {what}", what = super::super::dice::show(s)),
                };
                said!(
                    "{name}   •   Point {number} of {points}   •   {strand_value}{wide}   •   {strand_time}   •   {shape}",
                    name,
                    number = i + 1,
                    points = points.len(),
                    strand_value = self.strand_value(p.owner, &p.param, value),
                    wide,
                    strand_time = self.strand_time(*at),
                    shape
                )
            }
            (_, 0) => {
                let v = self.strand_now(p.owner, &p.param);
                let v = self.strand_value(p.owner, &p.param, v);
                let n = arrange::count(points.len(), "point");
                let more = match self.now.session.setting_rests(p.owner, &p.param) {
                    true => "   •   Rests while its device is deactivated",
                    false => "",
                };
                said!("{group} • {name}   •   {v}   •   {n}{more}", group, name, v, n, more)
            }
            _ => said!("{all} points selected", all),
        };
    }
    /// Why a key of the lanes cannot do anything now.
    pub(in crate::studio) fn strand_refusal(&self, k: Key) -> Option<&'static str> {
        use Key::*;
        if !self.strands_ready() {
            return Some(NO_LANE);
        }
        let l = &self.arrange.strands;
        let p = l.at.as_ref()?;
        if let Block(d) = k {
            return self.blocks_refusal(p, d);
        }
        let looks = matches!(
            k,
            Step(_)
                | Extend(_)
                | All
                | Copy
                | Mark
                | Reach(_)
                | Lane(_)
                | Order(_)
                | Size(_)
                | Fold
                | Kind(_)
                | Close
                | Escape
        );
        if !looks {
            if self.live.running {
                return Some(commands::LIVE);
            }
            if self.capturing() {
                return Some(commands::TAKING);
            }
            if p.param == Param::Tempo && self.tempo_led() {
                return Some(super::super::pace::FOLLOWING);
            }
        }
        let aimed = l.mark.is_some() || !l.chosen.is_empty();
        let points = self.strand_points(p.owner, &p.param);
        let steps = self.strand_steps(p.owner, &p.param) > 0;
        let two = l.mark.is_some() || l.chosen.iter().map(|c| c.times.len()).sum::<usize>() > 1;
        let hand = self.strand_hand_tool();
        let pen = l.pen.is_some() && hand == Tool::Pencil;
        let shaping = matches!(
            k,
            Raise(_)
                | RaiseFine(_)
                | Shift(_)
                | ShiftFine(_)
                | Scale(_)
                | Tilt(_)
                | Lean(_)
                | Stretch(_)
                | Bend(_)
                | Shape(_)
                | Mirror
                | Reverse
                | Thin
        );
        if shaping && !pen && l.mark.is_some() {
            let some = |m: &(Owner, Param)| !self.strand_points(m.0, &m.1).is_empty();
            if !l.marked.iter().any(some) {
                return Some(NO_CURVE);
            }
        }
        if let Shift(d) | ShiftFine(d) | Stretch(d) = k {
            let picked = l.chosen.iter().map(|c| c.times[0]).min();
            let first = l.mark.map(|m| m.0).or(picked);
            let fine = matches!(k, ShiftFine(_));
            let stuck = |at| self.strand_step(at, d, fine) == at;
            let short = |(a, b): (u64, u64)| self.strand_step(b, d, false) <= a;
            if matches!(k, Stretch(_)) {
                if l.mark.is_some_and(short) {
                    return Some(SHORT);
                }
            } else if first.is_some_and(stuck) {
                return Some(AT_START);
            }
        }
        match k {
            Range(_) => self.strand_range_refusal(false),
            NoRange | Dice => self.strand_range_refusal(true),
            Step(_) | Extend(_) if l.mark.is_none() && !pen && points.is_empty() => Some(NO_POINTS),
            All if points.is_empty() => Some(NO_POINTS),
            Raise(_) | RaiseFine(_) if pen => None,
            Raise(_) | RaiseFine(_) | Shift(_) | ShiftFine(_) | Scale(_) | Tilt(_) | Lean(_)
            | Delete | Copy | Cut | Mirror | Bend(_) | Shape(_)
                if !aimed =>
            {
                Some(NO_AIM)
            }
            Stretch(_) | Duplicate | Reverse | Thin if !two => {
                Some("Select two points or mark time first")
            }
            Bend(_) if p.param == Param::Tempo => Some(TEMPO_LINES),
            Bend(_) | Shape(_) if steps => Some(STEPS),
            Paste if l.copied.is_empty() => Some("Copy some automation first"),
            Use => match hand {
                Tool::Line | Tool::Shape if l.mark.is_none() => Some(NO_MARK),
                Tool::Erase if !aimed => Some(NO_AIM),
                _ => None,
            },
            Lane(d) | Reach(d) => {
                let other = l.here().and_then(|i| l.beside(i, d));
                match other {
                    None if p.cell && matches!(k, Lane(_)) => self.row_edge(d),
                    None => Some("No other lane there"),
                    Some(s) if matches!(k, Reach(_)) => {
                        let tempo = s.place.param == Param::Tempo || p.param == Param::Tempo;
                        tempo.then_some("Change the tempo on its own")
                    }
                    _ => None,
                }
            }
            Order(_) | Fold if p.cell => Some(super::ROW),
            Order(_) if p.cover || p.param == Param::Tempo => Some("This one stays at the top"),
            Size(_) | Fold if p.cover => Some("A curve over clips is as high as its track"),
            _ => None,
        }
    }
}
/// How often a shape can come, in quarter notes.
pub const PERIODS: [f64; 14] = [
    0.125,
    0.25,
    1. / 3.,
    0.375,
    0.5,
    2. / 3.,
    0.75,
    1.,
    1.5,
    2.,
    3.,
    4.,
    8.,
    16.,
];
pub fn period_name(p: f64) -> &'static str {
    const NAMES: [&str; 14] = [
        "1/32", "1/16", "1/8 T", "1/16 .", "1/8", "1/4 T", "1/8 .", "1/4", "1/4 .", "1/2", "1/2 .",
        "1/1", "2/1", "4/1",
    ];
    let near = |i: &usize| ((PERIODS[*i] - p).abs() * 1e6) as u64;
    NAMES[(0..NAMES.len()).min_by_key(near).unwrap_or(0)]
}
/// How far from what was drawn a curve with fewer points may be.
pub const CLOSE: [f32; 8] = [0.001, 0.002, 0.005, 0.01, 0.02, 0.03, 0.05, 0.1];

/// The key of the automation page that stands for the same step, so that steps
/// on the tempo go on with each other too.
fn tempo_key(k: Key) -> envelope::Key {
    use envelope::Key as E;
    match k {
        Key::Raise(d) => E::Raise(d),
        Key::RaiseFine(d) => E::RaiseFine(d),
        Key::Shift(d) => E::Shift(d),
        Key::ShiftFine(d) => E::ShiftFine(d),
        Key::Scale(d) => E::Grow(d),
        Key::Stretch(d) => E::Stretch(d),
        Key::Tilt(d) => E::Lane(d),
        Key::Lean(d) => E::Owner(d),
        Key::Bend(d) => E::Bend(d),
        Key::Step(d) => E::Step(d),
        Key::Extend(d) => E::Extend(d),
        _ => E::Typed,
    }
}
