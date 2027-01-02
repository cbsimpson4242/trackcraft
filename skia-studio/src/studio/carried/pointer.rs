// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer on the curves of notes and events. `Canvas` says where things
//! are, for the drawing as well as for the hand.
use super::*;
use crate::touch::room;

/// Distance in which the pointer finds a point, and the end of a curve.
const NEAR: f32 = 8.;
const EDGE: f32 = 5.;
/// Distance between points of a line drawn by hand.
const APART: f32 = 4.;

/// Maps the axis of an editor and the values of curves to pixels.
#[derive(Clone, Copy, Debug)]
pub struct Canvas {
    pub area: Area,
    /// What the left edge shows, and how much there is across.
    pub start: f64,
    pub span: f64,
}
impl Canvas {
    pub fn x(&self, at: f64) -> f32 {
        self.area.x + ((at - self.start) / self.span * f64::from(self.area.w)) as f32
    }
    pub fn at(&self, x: f32) -> f64 {
        self.start + f64::from((x - self.area.x) / self.area.w.max(1.)) * self.span
    }
    /// Height of a value from 0 to 1.
    pub fn y(&self, value: f32) -> f32 {
        self.area.y + 5. + (self.area.h - 10.).max(1.) * (1. - value)
    }
    pub fn value(&self, y: f32) -> f32 {
        (1. - (y - self.area.y - 5.) / (self.area.h - 10.).max(1.)).clamp(0., 1.)
    }
}

#[derive(Clone, Debug)]
enum Hold {
    /// Chosen points, by the one under the pointer.
    Points { at: u64, value: f32 },
    /// The way from a point to the next.
    Bend { at: u64 },
    /// Where the curve ends.
    End,
    /// A line drawn by hand, up to the last place.
    Draw { last: (f64, f32) },
    /// A frame around points, added to these.
    Frame {
        from: (f32, f32),
        to: (f32, f32),
        keep: Vec<u64>,
    },
    Knob(Dial),
    /// The eraser: points that it touches, or with Alt every one between where
    /// it came down and where it is. It was here last, and these are gone.
    Rub {
        part: bool,
        last: (f32, f32),
        gone: Vec<u64>,
    },
}
pub(in crate::studio) struct Grab {
    hold: Hold,
    /// The one whose time it goes by.
    holder: Holder,
    /// Where the pointer went down.
    from: (f32, f32),
    /// The curve and the chosen points then.
    before: Trace,
    chosen: Vec<u64>,
    moved: bool,
}
impl Grab {
    pub fn frame(&self) -> Option<[(f32, f32); 2]> {
        match &self.hold {
            Hold::Frame { from, to, .. } => Some([*from, *to]),
            _ => None,
        }
    }
}
/// How far a place is from the way between two others.
fn beside(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let t = match long > 0. {
        true => (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / long).clamp(0., 1.),
        false => 0.,
    };
    (a.0 + dx * t - p.0).hypot(a.1 + dy * t - p.1)
}
/// Points without those that a straight line leaves out by less than this.
pub fn thin(all: &[Point], most: f32) -> Vec<Point> {
    let mut keep = vec![false; all.len()];
    let mut work = vec![(0, all.len().saturating_sub(1))];
    while let Some((a, b)) = work.pop() {
        let (Some(p), Some(q)) = (all.get(a), all.get(b)) else {
            break;
        };
        (keep[a], keep[b]) = (true, true);
        let far = |k: usize| {
            let share = (all[k].at - p.at) as f32 / (q.at - p.at).max(1) as f32;
            (p.value + (q.value - p.value) * share - all[k].value).abs()
        };
        let worst = (a + 1..b).max_by(|x, y| far(*x).total_cmp(&far(*y)));
        if let Some(k) = worst.filter(|k| far(*k) > most) {
            work.extend([(a, k), (k, b)]);
        }
    }
    let kept = all.iter().zip(keep).filter(|p| p.1);
    kept.map(|p| *p.0).collect()
}

impl Studio {
    /// Where the curves are drawn.
    pub fn carried_canvas(&self) -> Option<Canvas> {
        if self.roll_ready() {
            let own = Action::Carried(Part::Area);
            let h = self.hits.iter().find(|h| h.action == own);
            let area = h.map_or(
                Area {
                    x: 0.,
                    y: 0.,
                    w: 960.,
                    h: 80.,
                },
                |h| Area {
                    x: h.x,
                    y: h.y,
                    w: h.w,
                    h: h.h,
                },
            );
            let f = self.midi.roll.frame(area);
            return Some(Canvas {
                area,
                start: f.start,
                span: f.span,
            });
        }
        let g = self.events_stage()?;
        Some(Canvas {
            area: g.area,
            start: g.start,
            span: g.span,
        })
    }
    /// A place on the grid, unless that is off or Alt is held. The start of the
    /// note or event is one as well.
    fn carried_snap(&self, h: &Holder, at: f64) -> f64 {
        if !self.snap || self.midi.roll.mods.alt {
            return at;
        }
        let line = match self.roll_ready() {
            true => {
                let grid = f64::from(self.midi.roll.grid.max(1));
                (at / grid).round() * grid
            }
            false => match self.events_scene() {
                Ok(s) => self.events_snap(&s, at) as f64,
                Err(_) => at,
            },
        };
        match (at - h.from).abs() <= (at - line).abs() || line < h.from {
            true => h.from,
            false => line,
        }
    }
    /// The one whose curve is under the pointer: of those that lie there, the
    /// one that leads, or one that has the shown curve.
    fn carried_under(&self, s: &Shown, g: &Canvas, x: f32) -> Option<usize> {
        let at = g.at(x);
        let slack = f64::from(room::reach(EDGE)) * g.span / f64::from(g.area.w.max(1.));
        let here = |k: &usize| {
            let h = &s.all[*k];
            h.from - slack <= at && at <= h.to + slack
        };
        let mut all: Vec<usize> = s.same.iter().copied().filter(here).collect();
        all.extend((0..s.all.len()).filter(here));
        all.first().copied()
    }
    pub(in crate::studio) fn carried_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.events.focus = false;
        match part {
            Part::Do(k) => {
                // The button puts away what is there.
                self.carried.focus = self.carried_shown();
                return self.carried_command(k);
            }
            Part::Pick(k) => {
                if let Some(f) = &mut self.carried.finder {
                    f.at = usize::from(k);
                }
                return self.carried_find_key(envelope::Key::Adjust(1));
            }
            Part::Turn(n) => return self.carried_find_key(envelope::Key::Lane(n.into())),
            Part::List => return Ok(()),
            _ => {}
        }
        self.focus_panel();
        self.carried.focus = true;
        self.roll_sync();
        self.carried.kept.clone_from(&self.carried.chosen);
        let mut shown = self.carried();
        if let Part::Trace(n) = part {
            if let Some(to) = shown.list.get(usize::from(n)) {
                self.carried.to = Some(to.clone());
                self.carried.chosen.clear();
                self.carried_tell();
            }
            return Ok(());
        }
        if let Part::Knob(dial) = part {
            if let Some(why) = self.carried_refusal(Key::Turn(dial, 1, false)) {
                bail!(why);
            }
            self.finish_write();
            let holder = *shown.lead().context(NONE)?;
            return self.carried_take(Hold::Knob(dial), holder, (x, y));
        }
        let g = self.carried_canvas().context("Nothing to hold here")?;
        let under = self.carried_under(&shown, &g, x);
        if shown.all.is_empty() || under.is_none() {
            self.carried.chosen.clear();
            return self.carried_other(&g, x);
        }
        let k = under.unwrap_or(0);
        if shown.trace.is_none() || shown.of(k).is_none() {
            self.carried_tell();
            bail!(match shown.trace {
                None => "Choose a setting for the curve first   •   A lists them",
                _ => "This one has no such curve yet. \"Same on all\" gives it one",
            });
        }
        if !shown.same.contains(&k) {
            // Its curve is another one, and is edited from now on.
            self.carried.lead = Some(shown.all[k].index);
            self.carried.chosen.clear();
            shown = self.carried();
        }
        if let Some(why) = self.carried_refusal(Key::Add) {
            bail!(why);
        }
        self.finish_write();
        let h = shown.all[k];
        let mut t = shown.trace.context(NONE)?;
        let mods = self.midi.roll.mods;
        if self.touch_erases() {
            self.carried.chosen.clear();
            let hold = Hold::Rub {
                part: mods.alt,
                last: (x, y),
                gone: vec![],
            };
            self.status = say("Drag over points of the curve to remove them, with Alt all on the way").into();
            self.carried_take(hold, h, (x, y))?;
            if let Some(grab) = &mut self.carried.grab {
                // It works where it comes down as well.
                grab.moved = true;
            }
            self.carried_motion(x, y);
            return Ok(());
        }
        let near = self.carried_near(&g, &h, &t, x, y);
        let at = h.time(&t, g.at(x));
        if let Some(p) = near {
            let on = self.carried.chosen.contains(&p.at);
            if (mods.shift || mods.ctrl) && on {
                self.carried.chosen.retain(|a| *a != p.at);
                self.carried_say();
                return Ok(());
            }
            if !on && !mods.shift && !mods.ctrl {
                self.carried.chosen.clear();
            }
            if !on {
                self.carried.chosen.push(p.at);
                self.carried.chosen.sort_unstable();
            }
            self.carried_say();
            let hold = Hold::Points {
                at: p.at,
                value: p.value,
            };
            return self.carried_take(hold, h, (x, y));
        }
        let end = g.x(h.place(&t, t.len as f64));
        // A finger takes it by its flag, so that points can be put beside it.
        let low = !room::on() || y >= g.area.y + g.area.h - room::LEAST.max(g.area.h / 3.);
        if (end - x).abs() <= room::reach(EDGE) && low && !mods.ctrl && !mods.shift {
            return self.carried_take(Hold::End, h, (x, y));
        }
        if mods.shift {
            let keep = self.carried.chosen.clone();
            let hold = Hold::Frame {
                from: (x, y),
                to: (x, y),
                keep,
            };
            return self.carried_take(hold, h, (x, y));
        }
        if mods.alt && !mods.ctrl {
            let all = &t.points;
            let i = all.partition_point(|p| p.at as f64 <= at);
            let from = i.checked_sub(1).filter(|_| i < all.len());
            let from = from.context("Alt+drag bends the way between two points")?;
            let at = all[from].at;
            return self.carried_take(Hold::Bend { at }, h, (x, y));
        }
        ensure!(t.points.len() < MAX_POINTS, "This curve is full");
        if at > t.len as f64 {
            // What is drawn behind its end makes the curve longer.
            let far = h.time(&t, self.carried_snap(&h, g.at(x))).round();
            let end = h.time(&t, h.to).round();
            t.len = (far.max(at.round()).min(end.max(1.)) as u64).clamp(t.len, MAX_LEN);
        }
        let value = self.carried_level(g.value(y));
        if mods.ctrl {
            let value = self.carried_inked(value);
            self.carried.chosen.clear();
            self.carried_take(Hold::Draw { last: (at, value) }, h, (x, y))?;
            self.carried_draw(t);
            self.carried_line((at, value), (at, value), &g, &h);
            return Ok(());
        }
        // A new point, which the pointer has in hand.
        let place = h.time(&t, self.carried_snap(&h, g.at(x))).round();
        let at = (place.max(0.) as u64).min(t.len);
        let i = t.points.partition_point(|p| p.at < at);
        let shape = match i.checked_sub(1).map(|i| t.points[i].shape) {
            Some(Shape::Hold) => Shape::Hold,
            _ => Shape::Linear,
        };
        t.points.retain(|p| p.at != at);
        t.points.insert(i, Point::new(at, value, shape));
        self.carried.chosen = vec![at];
        self.carried_take(Hold::Points { at, value }, h, (x, y))?;
        self.carried_draw(t.clone());
        if let Some(grab) = &mut self.carried.grab {
            (grab.before, grab.moved) = (t, true);
        }
        self.carried_say();
        Ok(())
    }
    /// A press where none of the chosen ones is: whatever lies there is chosen.
    fn carried_other(&mut self, g: &Canvas, x: f32) -> Result<()> {
        if self.roll_ready() {
            self.midi.roll.choose_at(g.at(x));
        }
        self.carried_tell();
        Ok(())
    }
    fn carried_take(&mut self, hold: Hold, holder: Holder, from: (f32, f32)) -> Result<()> {
        let before = self.carried().trace.context(NONE)?;
        self.carried.grab = Some(Grab {
            hold,
            holder,
            from,
            before,
            chosen: self.carried.chosen.clone(),
            moved: false,
        });
        Ok(())
    }
    fn carried_near(&self, g: &Canvas, h: &Holder, t: &Trace, x: f32, y: f32) -> Option<Point> {
        let far = |p: &&Point| (g.x(h.place(t, p.at as f64)) - x).hypot(g.y(p.value) - y);
        let seen = |p: &&Point| {
            let at = h.place(t, p.at as f64);
            h.from - 1e-6 <= at && at <= h.to + 1e-6
        };
        let all = t.points.iter().filter(seen);
        let best = all.min_by(|a, b| far(a).total_cmp(&far(b)));
        best.filter(|p| far(p) <= room::reach(NEAR)).copied()
    }
    /// The level that a pen draws where the pointer is at `v`. These curves
    /// change nothing in their middle, as an offset does.
    fn carried_inked(&self, v: f32) -> f32 {
        let add = Some(auto::Layer::Add);
        let p = self.touch_level();
        p.map_or(v, |p| strands::fingers::pressed(add, p, v >= 0.5))
    }
    /// Choose the point at a place and give the curve the keys, for commands
    /// that work on what is chosen. False if there is none.
    pub(in crate::studio) fn carried_point_at(&mut self, x: f32, y: f32) -> Result<bool> {
        self.roll_sync();
        let shown = self.carried();
        let g = self.carried_canvas().context("Nothing to hold here")?;
        let k = self.carried_under(&shown, &g, x).filter(|k| shown.same.contains(k));
        let Some((k, t)) = k.zip(shown.trace.as_ref()) else {
            return Ok(false);
        };
        let Some(p) = self.carried_near(&g, &shown.all[k], t, x, y) else {
            return Ok(false);
        };
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.events.focus = false;
        self.focus_panel();
        self.carried.focus = true;
        if !self.carried.chosen.contains(&p.at) {
            self.carried.chosen = vec![p.at];
        }
        self.carried_say();
        Ok(true)
    }
    /// The middle comes easily.
    fn carried_level(&self, v: f32) -> f32 {
        let mods = self.midi.roll.mods;
        match (v - 0.5).abs() < 0.03 && !mods.shift && !mods.alt {
            true => 0.5,
            false => v,
        }
    }
    /// A straight line in the place of what the curve has between two places.
    fn carried_line(&mut self, a: (f64, f32), b: (f64, f32), g: &Canvas, h: &Holder) {
        let Some(mut t) = self.carried().trace else { return };
        let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        let gap = f64::from(APART) * 0.5 * g.span / f64::from(g.area.w.max(1.)) / h.unit(&t);
        let len = t.len as f64;
        let time = |x: f64| x.round().clamp(0., len) as u64;
        t.points.retain(|p| {
            let at = p.at as f64;
            at < a.0 - gap || at > b.0 + gap
        });
        for (at, v) in [a, b] {
            let at = time(at);
            let i = t.points.partition_point(|p| p.at < at);
            t.points.retain(|p| p.at != at);
            t.points.insert(i.min(t.points.len()), Point::new(at, v, Shape::Linear));
        }
        t.points.sort_by_key(|p| p.at);
        t.points.dedup_by_key(|p| p.at);
        self.carried_draw(t);
    }
    /// True if the pointer holds something here.
    pub(in crate::studio) fn carried_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(mut grab) = self.carried.grab.take() else {
            return false;
        };
        let far = (x - grab.from.0).abs().max((y - grab.from.1).abs());
        grab.moved |= far >= 2.;
        if grab.moved {
            if let Err(e) = self.carried_drag(&mut grab, x, y) {
                self.status = said!("{e:#}", e);
            }
        }
        self.carried.grab = Some(grab);
        true
    }
    fn carried_drag(&mut self, grab: &mut Grab, x: f32, y: f32) -> Result<()> {
        let g = self.carried_canvas().context("Nothing to hold here")?;
        let fine = self.midi.roll.mods.shift;
        let h = grab.holder;
        let before = grab.before.clone();
        match &mut grab.hold {
            Hold::Knob(dial) => {
                let by = (grab.from.1 - y) / if fine { 10. } else { 2. };
                self.carried.chosen.clone_from(&grab.chosen);
                let by = match dial {
                    Dial::Length if !fine => (by / 10.).round() * 5.,
                    _ => by,
                };
                self.carried_dial(*dial, &before, by)?;
            }
            Hold::Points { at, value } => {
                let to = h.time(&before, self.carried_snap(&h, g.at(x)));
                // The hand stays where it took hold of the point.
                let far = (x - grab.from.0).abs() >= 2.;
                let dt = if far { to.round() as i64 - *at as i64 } else { 0 };
                let up = self.carried_level(g.value(y)) - *value;
                let mut t = before;
                let chosen = grab.chosen.clone();
                self.carried_carry(&mut t, &chosen, dt, up);
                self.carried_draw(t);
                self.carried_say();
            }
            Hold::Bend { at } => {
                let mut t = before;
                let up = (grab.from.1 - y) / g.area.h.max(1.) * 2.;
                let i = t.points.iter().position(|p| p.at == *at);
                if let Some(i) = i {
                    let rises = t.points.get(i + 1).is_some_and(|b| b.value >= t.points[i].value);
                    let by = match t.points[i].shape {
                        Shape::Smooth(..) => up,
                        _ if rises => -up,
                        _ => up,
                    };
                    t.points[i].shape = t.points[i].shape.turn(by);
                    self.status = said!("Bend {shape:+.0}%", shape = t.points[i].shape.amount() * 100. + 0.);
                }
                self.carried_draw(t);
            }
            Hold::End => {
                let to = h.time(&before, self.carried_snap(&h, g.at(x)));
                let t = resized(&before, to.round().max(1.) as u64);
                self.status = said!("The curve is {length_name} long", length_name = length_name(&t));
                self.carried_draw(t);
            }
            Hold::Draw { last } => {
                let to = (h.time(&before, g.at(x)), self.carried_inked(g.value(y)));
                let from = g.x(h.place(&before, last.0));
                if (x - from).abs() >= APART {
                    let last = std::mem::replace(last, to);
                    self.carried_line(last, to, &g, &h);
                }
            }
            Hold::Rub { part, last, gone } => {
                let place = |p: &Point| (g.x(h.place(&before, p.at as f64)), g.y(p.value));
                let reach = room::reach(NEAR);
                let (from, to) = (std::mem::replace(last, (x, y)), (x, y));
                let (l, r) = (grab.from.0.min(x), grab.from.0.max(x));
                let hit = |p: &&Point| match *part {
                    true => (l..=r).contains(&place(p).0) || beside(place(p), from, to) <= reach,
                    false => beside(place(p), from, to) <= reach,
                };
                if *part {
                    gone.clear();
                }
                let more: Vec<u64> = before.points.iter().filter(hit).map(|p| p.at).collect();
                gone.extend(more.into_iter().filter(|at| !gone.contains(at)).collect::<Vec<_>>());
                self.status = match gone.len() {
                    0 => say("Drag over points of the curve to remove them").into(),
                    1 => say("1 point to remove").into(),
                    n => said!("{n} points to remove", n),
                };
                let mut t = before;
                t.points.retain(|p| !gone.contains(&p.at));
                self.carried_draw(t);
            }
            Hold::Frame { from, to, keep } => {
                *to = (x, y);
                let (l, r) = (from.0.min(x), from.0.max(x));
                let (a, b) = (from.1.min(y), from.1.max(y));
                let inside = |p: &&Point| {
                    let at = (g.x(h.place(&before, p.at as f64)), g.y(p.value));
                    (l..=r).contains(&at.0) && (a..=b).contains(&at.1)
                };
                let mut all: Vec<u64> = before.points.iter().filter(inside).map(|p| p.at).collect();
                all.extend(keep.iter());
                all.sort_unstable();
                all.dedup();
                self.status = match all.len() {
                    1 => say("1 point chosen").into(),
                    n => said!("{n} points chosen", n),
                };
                self.carried.chosen = all;
            }
        }
        Ok(())
    }
    pub(in crate::studio) fn carried_held(&self) -> bool {
        self.carried.grab.is_some()
    }
    /// The pointer let go. True if it had hold of something.
    pub(super) fn carried_let_go(&mut self) -> bool {
        self.carried.grab.take().is_some()
    }
    /// Right click: remove a point, or turn a button the other way.
    pub(in crate::studio) fn carried_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        if self.carried.grab.is_some() {
            return Ok(());
        }
        self.release()?;
        match part {
            Part::Do(k) => self.carried_command(match k {
                Key::Shape(d) => Key::Shape(-d),
                Key::Figure(d) => Key::Figure(-d),
                Key::Trace(d) => Key::Trace(-d),
                k => k,
            }),
            Part::Area => {
                self.carried.focus = true;
                let shown = self.carried();
                let g = self.carried_canvas().context("Nothing to hold here")?;
                let k = self.carried_under(&shown, &g, x);
                let Some((k, t)) = k.zip(shown.trace.as_ref()).filter(|k| shown.same.contains(&k.0)) else {
                    return Ok(());
                };
                let p = self.carried_near(&g, &shown.all[k], t, x, y);
                self.carried.chosen = vec![p.context("Right click a point to remove it")?.at];
                self.carried_command(Key::Delete)
            }
            _ => Ok(()),
        }
    }
    /// Shape of the pointer over curves, or while it holds one.
    pub(in crate::studio) fn carried_pointer(&self) -> Option<roll::Pointer> {
        use roll::Pointer::*;
        if let Some(g) = &self.carried.grab {
            return Some(match g.hold {
                Hold::Knob(_) | Hold::Bend { .. } => Level,
                Hold::Points { .. } => Move,
                Hold::End => Resize,
                Hold::Draw { .. } | Hold::Frame { .. } | Hold::Rub { .. } => Draw,
            });
        }
        let Some(Action::Carried(part)) = self.hover else {
            return None;
        };
        Some(match part {
            Part::Area => Draw,
            Part::Knob(_) => Level,
            Part::List => Arrow,
            _ => Hand,
        })
    }
}
