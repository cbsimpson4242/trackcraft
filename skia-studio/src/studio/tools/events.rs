// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools on the events inside a clip, in the audio editor and on tall
//! clips of the arrangement. All of them end in `Session::edit_events`.
use super::super::super::tools::{Stroke as Any, Tool};
use super::*;
use std::collections::BTreeMap;

pub struct Stroke {
    pub tool: Tool,
    second: bool,
    stage: Stage,
    /// From a place in a later round of a loop to the same in the first.
    shift: f64,
    /// Content frames on the grid.
    pub from: i64,
    pub to: i64,
    last: (f32, f32),
    /// Events that go, or the one that is drawn on.
    pub hit: Vec<usize>,
    /// Points of the curve on show that go: event and number.
    points: Vec<(usize, usize)>,
    drawn: BTreeMap<u64, f32>,
    base: Revision,
    held: Vec<usize>,
}

/// Events that lie in a stretch of the content.
fn between(s: &Scene, a: i64, b: i64) -> Vec<usize> {
    let all = s.events().iter().enumerate();
    all.filter(|(_, e)| (e.start as i64) < b && e.end() as i64 > a)
        .map(|x| x.0)
        .collect()
}
/// Events that lie over one frame.
fn under(s: &Scene, at: i64) -> Vec<usize> {
    let all = s.events().iter().enumerate();
    all.filter(|(_, e)| (e.start as i64) < at && at < e.end() as i64)
        .map(|x| x.0)
        .collect()
}

impl Studio {
    pub(in crate::studio) fn events_tool(
        &mut self,
        hit: Hit,
        tool: Tool,
        second: bool,
        x: f32,
        y: f32,
    ) -> Result<()> {
        if matches!(hit.action, Action::Event(Part::Clip(..))) {
            self.inspector.focus = false;
            self.arrange.focus = true;
        } else {
            self.focus_panel();
            self.events.focus = false;
        }
        if tool != Tool::Time {
            self.editable()?;
        }
        self.hands.marking = tool == Tool::Time;
        let s = self.events_scene()?;
        let stage = match hit.action {
            Action::Event(Part::Clip(..)) => self.events_strip(&s.c, hit),
            _ => self.events_stage(),
        };
        let stage = stage.context("Nothing to hold here")?;
        let (at, by) = self.events_round(&s.c, &stage, x);
        let snapped = self.events_snap(&s, at);
        let zone = stage.touch(s.events(), &self.events.picks, Lane::Onsets, x + by, y);
        let e = &mut self.events;
        (e.later, e.held, e.draft, e.point) = (None, None, None, None);
        let mut stroke = Stroke {
            tool,
            second,
            stage,
            shift: at - stage.at(x),
            from: snapped,
            to: snapped,
            last: (x, y),
            hit: vec![],
            points: vec![],
            drawn: BTreeMap::new(),
            base: self.now.clone(),
            held: self.events.picks.clone(),
        };
        if tool == Tool::Pencil {
            let on = "Draw on an event. Without a curve on show the pencil draws fades";
            let k = zone.event().context(on)?;
            stroke.hit = vec![k];
            self.events.picks = vec![k];
        }
        self.events_stroke(&mut stroke, x, y);
        self.hands.stroke = Some(Any::Events(stroke));
        Ok(())
    }
    pub(in crate::studio) fn events_stroke(&mut self, s: &mut Stroke, x: f32, y: f32) {
        if let Err(e) = self.events_follow(s, x, y) {
            self.status = said!("{e:#}", e);
        }
        s.last = (x, y);
    }
    fn events_follow(&mut self, st: &mut Stroke, x: f32, y: f32) -> Result<()> {
        self.now = st.base.clone();
        let s = self.events_scene()?;
        let lane = self.events.lane;
        st.to = self.events_snap(&s, st.stage.at(x) + st.shift);
        let (dx, dy) = (x - st.last.0, y - st.last.1);
        let count = (dx.hypot(dy) / 2.).ceil().clamp(1., 1000.);
        let last = st.last;
        let way = (0..=count as i32).map(|k| {
            let t = k as f32 / count;
            (last.0 + dx * t, last.1 + dy * t)
        });
        let (a, b) = (st.from.min(st.to), st.from.max(st.to));
        match st.tool {
            Tool::Pointer | Tool::Audition | Tool::Spray => {}
            Tool::Time => {
                self.events.picks = between(&s, a, b);
                self.events.band = Some((a as f64, b as f64));
                self.status = said!("{picks} events in the marked time", picks = self.events.picks.len());
            }
            Tool::Pencil if lane.curved() => {
                let k = st.hit[0];
                let e = &s.events()[k];
                for (x, y) in way {
                    let at = self.events_snap(&s, st.stage.at(x) + st.shift) as f64;
                    let at = at.clamp(e.start as f64, e.end() as f64 - 1.);
                    let v = self.events_level(st.stage.value(y));
                    st.drawn.insert(point_frame(e, lane, at)?, v);
                }
                let ends = st.drawn.keys().next().zip(st.drawn.keys().last());
                let (first, last) = ends.map_or((0, 0), |(a, b)| (*a, *b));
                let mut all = raw_points(e, lane);
                all.retain(|p| p.at < first || p.at > last);
                all.extend(
                    st.drawn
                        .iter()
                        .map(|(at, v)| Point::new(*at, *v, Shape::Linear)),
                );
                all.sort_by_key(|p| p.at);
                self.events_draw(k, all)?;
                self.status = said!("{drawn} points drawn", drawn = st.drawn.len());
            }
            Tool::Pencil => {
                let k = st.hit[0];
                let e = &s.events()[k];
                let (start, end) = (e.start as i64, e.end() as i64);
                let out = st.from > (start + end) / 2;
                let to = st.to.clamp(start, end);
                let len = if out { end - to } else { to - start } as u64;
                let shape = if out {
                    e.level.shape.1
                } else {
                    e.level.shape.0
                };
                let base = st.base.clone();
                self.events_live(&base, &vec![(vec![k], Op::Fade { out, len, shape })])?;
                let side = if out { "out" } else { "in" };
                self.status = said!("Fade {side} {what} ms", side, what = len * 1000 / RATE as u64);
            }
            Tool::Knife => {
                let n = self.events_cuts(st, &s).len();
                self.status = said!("{n} cuts inside the clip", n);
            }
            Tool::Eraser if st.second => {
                st.hit = between(&s, a, b);
                self.status = said!("Part of {hit} events to delete", hit = st.hit.len());
            }
            Tool::Eraser => {
                for (x, y) in way {
                    let x = x + st.stage.x(st.stage.at(x) + st.shift) - x;
                    let everything: Vec<usize> = (0..s.events().len()).collect();
                    let picks = if lane.curved() {
                        &everything
                    } else {
                        &self.events.picks
                    };
                    match st.stage.touch(s.events(), picks, lane, x, y) {
                        Zone::Point(k, i) if !st.points.contains(&(k, i)) => st.points.push((k, i)),
                        Zone::Empty | Zone::Point(..) => {}
                        zone if !lane.curved() => {
                            let k = zone.event().unwrap_or(0);
                            if !st.hit.contains(&k) {
                                st.hit.push(k);
                            }
                        }
                        _ => {}
                    }
                }
                self.status = match lane.curved() {
                    true => said!("{points} points to delete", points = st.points.len()),
                    false => said!("{hit} events to delete", hit = st.hit.len()),
                };
            }
        }
        Ok(())
    }
    fn events_cuts(&self, st: &Stroke, s: &Scene) -> Vec<u64> {
        let (a, b) = (st.from.min(st.to), st.from.max(st.to));
        if !st.second || a == b {
            return vec![st.to.max(0) as u64];
        }
        self.events_lines(s, a - 1, b + 1)
    }
    /// Lines of the grid between two content frames.
    fn events_lines(&self, s: &Scene, a: i64, b: i64) -> Vec<u64> {
        let song = |at: i64| (at + s.zero()).max(0) as u64;
        let lines = self
            .now
            .session
            .step_lines((song(a), song(b)), self.wave_grid());
        lines
            .into_iter()
            .map(|t| (t as i64 - s.zero()).max(0) as u64)
            .collect()
    }
    /// What the drawing marks: content frames where a knife cuts, or both ends
    /// of a part that goes, and whether it is a knife.
    pub fn events_mark(&self) -> Option<(Vec<u64>, bool)> {
        let Some(Any::Events(st)) = &self.hands.stroke else {
            return None;
        };
        match st.tool {
            Tool::Knife => Some((self.events_cuts(st, &self.events_scene().ok()?), true)),
            Tool::Eraser if st.second => {
                let ends = (st.from.min(st.to), st.from.max(st.to));
                Some((vec![ends.0.max(0) as u64, ends.1.max(0) as u64], false))
            }
            _ => None,
        }
    }
    /// Events that an eraser has touched.
    pub fn events_gone(&self) -> &[usize] {
        match &self.hands.stroke {
            Some(Any::Events(st)) if st.tool == Tool::Eraser && !st.second => &st.hit,
            _ => &[],
        }
    }
    pub(in crate::studio) fn events_undone(&mut self, st: Stroke) {
        self.now = st.base;
        let e = &mut self.events;
        (e.later, e.draft, e.band) = (None, None, None);
        e.picks = st.held;
    }
    pub(in crate::studio) fn events_done(&mut self, st: Stroke) -> Result<()> {
        self.events.band = None;
        let status = std::mem::take(&mut self.status);
        self.now = st.base.clone();
        let s = self.events_scene()?;
        match st.tool {
            Tool::Pointer | Tool::Audition | Tool::Spray => Ok(()),
            Tool::Time => {
                self.status = status;
                self.events_marked(&s, st.from.min(st.to), st.from.max(st.to))
            }
            Tool::Pencil => {
                if let Some((steps, doing)) = self.events.later.take() {
                    self.events.draft = None;
                    return self.events_run(steps, doing, status);
                }
                let k = st.hit[0];
                if self.events.lane.curved() {
                    let e = &s.events()[k];
                    let ends = st.drawn.keys().next().zip(st.drawn.keys().last());
                    let (first, last) = ends.map_or((0, 0), |(a, b)| (*a, *b));
                    let mut all = raw_points(e, self.events.lane);
                    all.retain(|p| p.at < first || p.at > last);
                    let new = st.drawn.iter();
                    all.extend(new.map(|(at, v)| Point::new(*at, *v, Shape::Linear)));
                    all.sort_by_key(|p| p.at);
                    let step = vec![(vec![k], curve_op(self.events.lane, all))];
                    return self.events_run(step, "Drawing", status);
                }
                let e = &s.events()[k];
                let (start, end) = (e.start as i64, e.end() as i64);
                let out = st.from > (start + end) / 2;
                let to = st.to.clamp(start, end);
                let len = if out { end - to } else { to - start } as u64;
                let shape = if out {
                    e.level.shape.1
                } else {
                    e.level.shape.0
                };
                let step = vec![(vec![k], Op::Fade { out, len, shape })];
                self.events_run(step, "Fading", status)
            }
            Tool::Knife => {
                let cuts = self.events_cuts(&st, &s);
                self.events_cut(&s, cuts)
            }
            Tool::Eraser if st.second => {
                self.events_rub(&s, st.from.min(st.to), st.from.max(st.to))
            }
            Tool::Eraser if self.events.lane.curved() => self.events_unpoints(&s, st.points),
            Tool::Eraser => {
                ensure!(!st.hit.is_empty(), "Nothing to erase here");
                let mut picks = st.hit;
                picks.sort_unstable();
                let step = vec![(picks, Op::Delete { close: false })];
                self.events_run(step, "Deleting", "Events deleted")
            }
        }
    }
    /// Mark the time of some content in the arrangement as well.
    fn events_marked(&mut self, s: &Scene, a: i64, b: i64) -> Result<()> {
        self.events_say();
        if a >= b {
            self.events.picks.clear();
            self.events_put_cursor(s, a as f64);
            return Ok(());
        }
        if let Place::Clip(_) = s.place {
            let song = |at: i64| (at + s.zero()).max(s.c.start as i64).min(s.c.end() as i64) as u64;
            let range = (song(a), song(b));
            self.arrange.range = (range.0 < range.1).then_some(range);
            self.arrange.mark_on(Some(vec![s.track]));
            if !self.events.focus {
                self.arrange.on = arrange::On::Time;
            }
        }
        Ok(())
    }
    fn events_cut(&mut self, s: &Scene, mut cuts: Vec<u64>) -> Result<()> {
        cuts.retain(|at| !under(s, *at as i64).is_empty());
        ensure!(!cuts.is_empty(), "Nothing to split here");
        let mut picks: Vec<usize> = cuts.iter().flat_map(|at| under(s, *at as i64)).collect();
        picks.sort_unstable();
        picks.dedup();
        let done = match cuts.len() {
            1 => say("Event split").into(),
            n => told!("Split at {n} grid lines", n),
        };
        let op = Op::Split(cuts, self.events_auto());
        self.events_run(vec![(picks, op)], "Splitting", done)
    }
    /// Take a part of the content away, whatever events lie there.
    fn events_rub(&mut self, s: &Scene, a: i64, b: i64) -> Result<()> {
        let picks = between(s, a, b);
        ensure!(
            a < b && !picks.is_empty(),
            "Drag over the part that should go"
        );
        let (a, b) = (a.max(0) as u64, b.max(0) as u64);
        let split = Op::Split(vec![a, b], None);
        // Cut first, on a copy, to see which events lie inside then.
        let mut next = self.now.session.clone();
        next.edit_events(s.track, s.place, &picks, &split, &Progress::default())?;
        let c = next.tracks[s.track]
            .lane
            .at_place(s.place)
            .context("Select a clip")?;
        let all = c.events().unwrap_or(&[]).iter().enumerate();
        let inside = all.filter(|(_, e)| a <= e.start && e.end() <= b);
        let inside: Vec<usize> = inside.map(|x| x.0).collect();
        let mut steps = vec![(picks, split), (inside, Op::Delete { close: false })];
        if next.tracks[s.track].lane == self.now.session.tracks[s.track].lane {
            steps.remove(0);
        }
        self.events_run(steps, "Deleting", "Part deleted")?;
        self.events.picks.clear();
        Ok(())
    }
    fn events_unpoints(&mut self, s: &Scene, mut gone: Vec<(usize, usize)>) -> Result<()> {
        ensure!(!gone.is_empty(), "Nothing to erase here");
        gone.sort_unstable();
        let lane = self.events.lane;
        let mut steps: Steps = vec![];
        for k in 0..s.events().len() {
            let own: Vec<usize> = gone.iter().filter(|p| p.0 == k).map(|p| p.1).collect();
            if own.is_empty() {
                continue;
            }
            let all = raw_points(&s.events()[k], lane).into_iter().enumerate();
            let left = all.filter(|p| !own.contains(&p.0)).map(|p| p.1).collect();
            steps.push((vec![k], curve_op(lane, left)));
        }
        self.events_run(steps, "Drawing", "Points deleted")
    }
    pub(in crate::studio) fn events_use(&mut self, tool: Tool, second: bool) -> Result<()> {
        let s = self.events_scene()?;
        let at = Self::events_fold(&s, self.events_cursor(&s)) as i64;
        let over = |k: &usize| {
            let e = &s.events()[*k];
            e.start as i64 <= at && at < e.end() as i64
        };
        let here = (0..s.events().len()).rfind(over);
        let marked = self
            .arrange
            .range
            .filter(|_| matches!(s.place, Place::Clip(_)));
        let marked = marked.map(|(a, b)| (a as i64 - s.zero(), b as i64 - s.zero()));
        match tool {
            Tool::Pointer => {
                let k = here.context("No event at the cursor")?;
                let picks = &mut self.events.picks;
                if !second {
                    picks.clear();
                }
                if let Err(i) = picks.binary_search(&k) {
                    picks.insert(i, k);
                }
                self.events_say();
                Ok(())
            }
            Tool::Time => {
                let song = (at + s.zero()).max(0) as u64;
                let Some(from) = self.hands.began.take().filter(|f| *f != song) else {
                    self.hands.began = Some(song);
                    self.status =
                        say("Marking begins here   •   Move the cursor and use the tool again").into();
                    return Ok(());
                };
                let from = from as i64 - s.zero();
                self.events.picks = between(&s, from.min(at), from.max(at));
                self.events_marked(&s, from.min(at), from.max(at))
            }
            Tool::Audition | Tool::Spray => Ok(()),
            Tool::Pencil if second => self.events_use(Tool::Eraser, false),
            Tool::Pencil if self.events.lane.curved() => self.events_command(Key::Add),
            Tool::Pencil => {
                let k = here.context("No event at the cursor")?;
                let e = &s.events()[k];
                let (start, end) = (e.start as i64, e.end() as i64);
                let out = at > (start + end) / 2;
                let len = if out { end - at } else { at - start } as u64;
                let shape = if out {
                    e.level.shape.1
                } else {
                    e.level.shape.0
                };
                let step = vec![(vec![k], Op::Fade { out, len, shape })];
                self.events_run(step, "Fading", "Fade drawn")
            }
            Tool::Knife if !second => self.events_cut(&s, vec![at.max(0) as u64]),
            Tool::Knife => {
                let k = here.map(|k| (s.events()[k].start as i64, s.events()[k].end() as i64));
                let (a, b) = marked.or(k).context("Mark some time, or go to an event")?;
                let lines = self.events_lines(&s, a, b);
                self.events_cut(&s, lines)
            }
            Tool::Eraser if second => {
                let (a, b) = marked.context("Mark some time first")?;
                self.events_rub(&s, a, b)
            }
            Tool::Eraser if self.events.point.is_some() => self.events_command(Key::Delete(false)),
            Tool::Eraser => {
                let k = here.context("No event at the cursor")?;
                let step = vec![(vec![k], Op::Delete { close: false })];
                self.events_run(step, "Deleting", "Events deleted")
            }
        }
    }
}
