// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools on an automation curve: time over its points, drawing by hand,
//! points that leave the line as it is, and the eraser.
use super::super::tools::{Stroke as Any, Tool};
use super::*;
use std::collections::BTreeMap;

pub struct Stroke {
    pub tool: Tool,
    second: bool,
    hit: Hit,
    base: Revision,
    /// The curve before it, and as it will be.
    all: Vec<Point>,
    next: Vec<Point>,
    from: (u64, f32),
    to: (u64, f32),
    last: (f32, f32),
    drawn: BTreeMap<u64, f32>,
}

impl Studio {
    pub(in crate::studio) fn curve_tool(
        &mut self,
        hit: Hit,
        tool: Tool,
        second: bool,
        x: f32,
        y: f32,
    ) -> Result<()> {
        self.focus_panel();
        self.curve_ready_to_edit()?;
        self.envelope.focus = Some(Control::Graph);
        self.curve_param()
            .context("Add a curve first. Press A to choose a parameter")?;
        self.curve_hands_off();
        let spot = self.curve_spot(hit, x, y);
        let all = self.curve_points();
        let mut s = Stroke {
            tool,
            second,
            hit,
            base: self.now.clone(),
            next: all.clone(),
            all,
            from: spot,
            to: spot,
            last: (x, y),
            drawn: BTreeMap::new(),
        };
        self.curve_stroke(&mut s, x, y);
        self.hands.stroke = Some(Any::Curve(s));
        Ok(())
    }
    pub(in crate::studio) fn curve_stroke(&mut self, s: &mut Stroke, x: f32, y: f32) {
        s.to = self.curve_spot(s.hit, x, y);
        let (a, b) = (s.from.0.min(s.to.0), s.from.0.max(s.to.0));
        let (dx, dy) = (x - s.last.0, y - s.last.1);
        let count = (dx.hypot(dy) / 2.).ceil().clamp(1., 1000.);
        let way = (0..=count as i32).map(|k| {
            let t = k as f32 / count;
            (s.last.0 + dx * t, s.last.1 + dy * t)
        });
        match s.tool {
            Tool::Pointer | Tool::Audition | Tool::Spray => {}
            Tool::Time => {
                let (low, high) = self.curve_range();
                let inside = s.all.iter().filter(|p| (a..=b).contains(&p.at));
                self.envelope.selected = inside.map(|p| p.at).collect();
                self.envelope.page.frame = Some([(a, low), (b, high)]);
                self.status = said!("{selected} points selected", selected = self.envelope.selected.len());
            }
            Tool::Pencil => {
                for (x, y) in way {
                    let (at, value) = self.curve_spot(s.hit, x, y);
                    let value = self.curve_inked(value);
                    s.drawn.insert(at, value);
                }
                let first = s.drawn.keys().next().copied().unwrap_or(a);
                let last = s.drawn.keys().last().copied().unwrap_or(b);
                let mut next = s.all.clone();
                next.retain(|p| p.at < first || p.at > last);
                let shape = self.curve_shape(&s.all, first);
                next.extend(s.drawn.iter().map(|(at, v)| Point::new(*at, *v, shape)));
                next.sort_by_key(|p| p.at);
                s.next = next;
                self.status = said!("{drawn} points drawn", drawn = s.drawn.len());
                self.curve_preview(s);
            }
            Tool::Knife => {
                let mut next = s.all.clone();
                for at in self.curve_cuts(s) {
                    auto::cut(&mut next, at);
                }
                s.next = next;
                let n = s.next.len().saturating_sub(s.all.len());
                self.status = said!("{n} points to add", n);
                self.curve_preview(s);
            }
            Tool::Eraser => {
                let gone: Vec<u64> = match s.second {
                    true => vec![],
                    false => way
                        .filter_map(|(x, y)| self.curve_near(s.hit, &s.next, x, y))
                        .collect(),
                };
                match s.second {
                    true => {
                        s.next = s
                            .all
                            .iter()
                            .filter(|p| !(a..=b).contains(&p.at))
                            .copied()
                            .collect()
                    }
                    false => s.next.retain(|p| !gone.contains(&p.at)),
                }
                let n = s.all.len() - s.next.len();
                self.status = said!("{n} points to delete", n);
                self.curve_preview(s);
            }
        }
        s.last = (x, y);
    }
    fn curve_cuts(&self, s: &Stroke) -> Vec<u64> {
        let (a, b) = (s.from.0.min(s.to.0), s.from.0.max(s.to.0));
        match s.second && a < b {
            true => {
                let around = (a.saturating_sub(1), b + 1);
                self.curve_lines(around)
            }
            false => vec![s.to.0],
        }
    }
    /// Show, and let playback hear, what a stroke comes to.
    fn curve_preview(&mut self, s: &Stroke) {
        if self.on_tempo() {
            return self.tempo_draft(s.next.clone());
        }
        let Some(param) = self.curve_param() else {
            return;
        };
        let owner = self.curve_owner();
        if auto::store(&mut self.now.session, owner, &param, s.next.clone()).is_ok() {
            self.curve_play(owner, &param);
        }
    }
    /// Put back what was there before a stroke.
    pub(in crate::studio) fn curve_let_go(&mut self, s: Stroke) {
        self.envelope.page.frame = None;
        if self.on_tempo() {
            self.tempo.draft = None;
            return;
        }
        self.now = s.base;
        if let Some(param) = self.curve_param() {
            self.curve_play(self.curve_owner(), &param);
        }
    }
    pub(in crate::studio) fn curve_done(&mut self, s: Stroke) -> Result<()> {
        let (tool, next, same) = (s.tool, s.next.clone(), s.next == s.all);
        let new: Vec<u64> = match tool {
            Tool::Pencil => s.drawn.keys().copied().collect(),
            _ => next
                .iter()
                .map(|p| p.at)
                .filter(|t| s.all.iter().all(|p| p.at != *t))
                .collect(),
        };
        let (a, b) = (s.from.0.min(s.to.0), s.from.0.max(s.to.0));
        self.curve_let_go(s);
        if tool == Tool::Time && self.curve_slot().is_some() {
            // The arrangement has another time.
            return Ok(());
        }
        if tool == Tool::Time {
            let song = self.curve_owner() == Owner::PROJECT;
            self.arrange.range = (a < b).then_some((a, b));
            self.arrange.mark_on((!song).then(|| vec![self.now.track]));
            self.arrange.on = arrange::On::Time;
            return Ok(());
        }
        if same {
            return Ok(());
        }
        self.curve_edit(None, next)?;
        self.curve_pick(new);
        self.curve_says();
        Ok(())
    }
    pub(in crate::studio) fn curve_use(&mut self, tool: Tool, second: bool) -> Result<()> {
        let at = self.curve_cursor().min(self.curve_end());
        self.curve_param()
            .context("Add a curve first. Press A to choose a parameter")?;
        match tool {
            Tool::Pointer => {
                let points = self.curve_points();
                let near = points.iter().min_by_key(|p| p.at.abs_diff(at));
                let near = near.context("This curve has no points")?.at;
                if !second {
                    self.envelope.selected.clear();
                }
                if !self.envelope.selected.contains(&near) {
                    self.envelope.selected.push(near);
                }
                self.curve_says();
                Ok(())
            }
            Tool::Time => {
                let Some(from) = self.hands.began.take().filter(|f| *f != at) else {
                    self.hands.began = Some(at);
                    self.status =
                        say("Marking begins here   •   Move the playhead and use the tool again").into();
                    return Ok(());
                };
                let (a, b) = (from.min(at), from.max(at));
                let inside = self.curve_points().into_iter().map(|p| p.at);
                self.envelope.selected = inside.filter(|t| (a..=b).contains(t)).collect();
                if self.curve_slot().is_some() {
                    self.curve_says();
                    return Ok(());
                }
                self.arrange.range = Some((a, b));
                let song = self.curve_owner() == Owner::PROJECT;
                self.arrange.mark_on((!song).then(|| vec![self.now.track]));
                self.curve_says();
                Ok(())
            }
            Tool::Pencil | Tool::Knife if !second => self.curve_key(Key::Insert, false),
            Tool::Knife => {
                let points = self.curve_points();
                let ends = points.first().zip(points.last()).map(|(a, b)| (a.at, b.at));
                let range = self
                    .arrange
                    .range
                    .filter(|_| self.curve_slot().is_none())
                    .or(ends)
                    .context("Mark some time first")?;
                let mut next = points;
                for at in self.curve_lines(range) {
                    auto::cut(&mut next, at);
                }
                self.curve_edit(None, next).map(|_| ())
            }
            Tool::Eraser
                if second && self.arrange.range.is_some() && self.curve_slot().is_none() =>
            {
                let (a, b) = self.arrange.range.unwrap_or_default();
                let mut next = self.curve_points();
                next.retain(|p| !(a..=b).contains(&p.at));
                self.curve_edit(None, next)?;
                self.envelope.selected.clear();
                Ok(())
            }
            Tool::Pencil | Tool::Eraser => self.curve_key(Key::Delete, false),
            Tool::Audition | Tool::Spray => Ok(()),
        }
    }
}
