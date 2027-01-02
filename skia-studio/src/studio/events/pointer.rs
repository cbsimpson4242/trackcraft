// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer on events, in the editor and on tall clips of the arrangement.
//! `Stage` says where things are, for the drawing as well as for the hand.
use super::*;
use crate::studio::roll::Area;

#[path = "../tools/events.rs"]
pub(in crate::studio) mod strokes;

/// Pointer reach around edges, points and handles.
const REACH: f32 = 5.;
/// The upper edge of an event, which sets its gain.
const TOP: f32 = 6.;
/// Side of the squares that set fades.
pub const GRIP: f32 = 9.;

/// Maps the clip's own time to pixels.
#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub area: Area,
    /// Content frame at the left edge, and how many there are across.
    pub start: f64,
    pub span: f64,
}
impl Stage {
    pub fn x(&self, at: f64) -> f32 {
        self.area.x + ((at - self.start) / self.span * f64::from(self.area.w)) as f32
    }
    pub fn at(&self, x: f32) -> f64 {
        self.start + f64::from((x - self.area.x) / self.area.w) * self.span
    }
    /// Height of a value from 0 to 1.
    pub fn y(&self, value: f32) -> f32 {
        let room = (self.area.h - 8.).max(1.);
        self.area.y + 4. + room * (1. - value)
    }
    pub fn value(&self, y: f32) -> f32 {
        let room = (self.area.h - 8.).max(1.);
        (1. - (y - self.area.y - 4.) / room).clamp(0., 1.)
    }
    /// What is under the pointer. Chosen events come before those above them.
    pub fn touch(&self, events: &[Audio], picks: &[usize], lane: Lane, x: f32, y: f32) -> Zone {
        if lane.curved() {
            for &k in picks {
                let Some(e) = events.get(k) else { continue };
                let far = |p: &(f64, Point)| (self.x(p.0) - x).hypot(self.y(p.1.value) - y);
                let all = points(e, lane);
                let seen = (0..all.len()).filter(|i| inside(e, all[*i].0));
                let near = seen.min_by(|a, b| far(&all[*a]).total_cmp(&far(&all[*b])));
                if let Some(i) = near.filter(|i| far(&all[*i]) <= REACH + 3.) {
                    return Zone::Point(k, i);
                }
            }
        }
        let at = self.at(x);
        let edge = f64::from(REACH) * self.span / f64::from(self.area.w.max(1.));
        let near = |k: &usize| {
            let e = &events[*k];
            e.start as f64 - edge <= at && at <= e.end() as f64 + edge
        };
        let within = |k: &usize| {
            let e = &events[*k];
            e.start as f64 <= at && at < e.end() as f64
        };
        let own = picks.iter().copied().filter(|k| *k < events.len());
        let mut own = own.filter(near).collect::<Vec<_>>();
        own.sort_by_key(|k| !within(k));
        let all = || (0..events.len()).rev();
        let found = own.first().copied();
        let found = found.or_else(|| all().find(within)).or_else(|| all().find(near));
        let Some(k) = found else { return Zone::Empty };
        let e = &events[k];
        if lane != Lane::Events {
            return if within(&k) { Zone::Body(k) } else { Zone::Empty };
        }
        let (l, r) = (self.x(e.start as f64), self.x(e.end() as f64));
        let wide = r - l;
        if y < self.area.y + GRIP + 2. && wide >= 30. && picks.contains(&k) {
            for out in [false, true] {
                if (self.grip(e, out) - x).abs() <= GRIP / 2. + 1. {
                    return Zone::Fade(k, out);
                }
            }
        }
        // Narrow events keep a middle to hold them by.
        let reach = REACH.min(wide / 4.).max(1.5);
        if x < l + reach {
            Zone::Edge(k, true)
        } else if x > r - reach {
            Zone::Edge(k, false)
        } else if y < self.area.y + TOP && wide >= 12. {
            Zone::Top(k)
        } else {
            Zone::Body(k)
        }
    }
    /// Middle of the square that sets a fade.
    pub fn grip(&self, e: &Audio, out: bool) -> f32 {
        let (l, r) = (self.x(e.start as f64), self.x(e.end() as f64));
        let len = |f: u64| (f as f64 / self.span * f64::from(self.area.w)) as f32;
        let own = len(fade_len(e, out));
        match out {
            false => (l + own.max(GRIP + 2.)).min(r - GRIP),
            true => (r - own.max(GRIP + 2.)).max(l + GRIP),
        }
    }
}
/// Frames of a fade.
pub fn fade_len(e: &Audio, out: bool) -> u64 {
    let fade = if out { e.fade_out } else { e.fade_in };
    fade.map_or(0, |(a, b)| b.saturating_sub(a))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Empty,
    Body(usize),
    /// The left edge, if true.
    Edge(usize, bool),
    Top(usize),
    /// The fade out, if true.
    Fade(usize, bool),
    Point(usize, usize),
}
impl Zone {
    pub(super) fn event(self) -> Option<usize> {
        match self {
            Self::Empty => None,
            Self::Body(k)
            | Self::Edge(k, _)
            | Self::Top(k)
            | Self::Fade(k, _)
            | Self::Point(k, _) => Some(k),
        }
    }
}

#[derive(Clone, Debug)]
enum Hold {
    Move,
    Trim(bool),
    Stretch(bool),
    Slide,
    Gain,
    Fade(bool),
    Point(usize),
    /// An onset, by its content frame.
    Mark(u64),
    /// A warp marker of an event, by its frame in the audio.
    Pin(u64),
    Band,
    Scrub,
    Bar(f64),
    Knob(Dial),
}
pub(in crate::studio) struct Grab {
    hold: Hold,
    stage: Stage,
    /// Content frame where the pointer went down, in the first round of a loop,
    /// and what to add to get there from a later one.
    at: f64,
    shift: f64,
    /// The events that it is about, as they were numbered then.
    picks: Vec<usize>,
    /// The event under the pointer.
    event: usize,
    /// It went somewhere since it came down.
    moved: bool,
    /// The event is one of several that were chosen before.
    among: bool,
}

impl super::Events {
    /// A value or the level of an event is held.
    pub(in crate::studio) fn turns(&self) -> bool {
        let g = self.grab.as_ref();
        g.is_some_and(|g| matches!(g.hold, Hold::Knob(_) | Hold::Gain))
    }
}
impl Studio {
    /// The part of the window that shows the events of the editor.
    pub fn events_stage(&self) -> Option<Stage> {
        let found = self.hits.iter().find(|h| h.action == Action::Event(Part::Area));
        let s = self.events_scene().ok()?;
        let area = found.map_or(
            Area {
                x: 0.,
                y: 0.,
                w: 960.,
                h: 156.,
            },
            |h| Area {
                x: h.x,
                y: h.y,
                w: h.w,
                h: h.h,
            },
        );
        Some(Stage {
            area,
            start: s.c.offset as f64 + self.wave.start,
            span: self.wave.span.max(256.),
        })
    }
    /// The same for a clip of the arrangement.
    fn events_strip(&self, c: &Audio, hit: Hit) -> Option<Stage> {
        let r = self.ruler()?;
        Some(Stage {
            area: Area {
                x: r.x,
                y: hit.y,
                w: r.w,
                h: hit.h,
            },
            start: self.start as f64 - c.start as f64 + c.offset as f64,
            span: self.span.max(1) as f64,
        })
    }
    /// What a press on events of the arrangement is really about: the clip,
    /// wherever there is no event.
    pub(in crate::studio) fn events_hit(&self, hit: Hit, x: f32, y: f32) -> Hit {
        let Action::Event(Part::Clip(i, j)) = hit.action else {
            return hit;
        };
        let clip = Hit {
            action: Clip(i, j),
            ..hit
        };
        let m = self.midi.roll.mods;
        let t = self.now.session.tracks.get(i);
        let Some(c) = t.and_then(|t| t.lane.clips.get(j)) else {
            return clip;
        };
        let here = (i, j) == (self.now.track, self.now.clip) && self.events.focus;
        // Alt marks time, and Shift or Ctrl choose more clips, as elsewhere.
        let other = m.alt && !m.ctrl || (m.shift || m.ctrl) && !here;
        let Some(stage) = self.events_strip(c, hit).filter(|_| !other) else {
            return clip;
        };
        let picks = if here { &self.events.picks[..] } else { &[] };
        let x = x + self.events_round(c, &stage, x).1;
        match stage.touch(c.events().unwrap_or(&[]), picks, self.events.lane, x, y) {
            Zone::Empty => clip,
            _ => hit,
        }
    }
    /// The content frame under a pixel in the first round of a loop, and how
    /// many pixels that is away.
    fn events_round(&self, c: &Audio, stage: &Stage, x: f32) -> (f64, f32) {
        let at = stage.at(x);
        let first = match &c.reel {
            Some(r) if r.repeat.is_some() && at >= 0. => {
                r.fold(at as u64) as f64 + at.fract()
            }
            _ => at,
        };
        (first, stage.x(first) - stage.x(at))
    }
    pub(in crate::studio) fn events_press(
        &mut self,
        part: Part,
        hit: Hit,
        x: f32,
        y: f32,
    ) -> Result<()> {
        let twice = self.wave.twice();
        self.wave_clicks(1);
        if let Part::Do(k) = part {
            return self.events_command(k);
        }
        if let Part::Clip(i, j) = part {
            self.inspector.focus = false;
            self.arrange.focus = true;
            if (i, j) != (self.now.track, self.now.clip) || !self.events.focus {
                self.pick_clips(vec![(i, j)]);
                (self.now.track, self.now.clip) = (i, j);
                self.events.slot = None;
                self.events.focus = true;
                self.events_tidy();
                self.events.picks.clear();
            }
            if twice {
                return self.events_open_editor();
            }
        } else {
            self.focus_panel();
            self.events.focus = false;
        }
        let s = self.events_scene()?;
        let stage = match part {
            Part::Clip(..) => self.events_strip(&s.c, hit),
            _ => self.events_stage(),
        };
        let stage = stage.context("Nothing to hold here")?;
        let (at, by) = self.events_round(&s.c, &stage, x);
        let mut grab = Grab {
            hold: Hold::Scrub,
            stage,
            at,
            shift: at - stage.at(x),
            picks: vec![],
            event: 0,
            moved: false,
            among: false,
        };
        let mut changed = false;
        let mut base = self.now.clone();
        let e = &mut self.events;
        (e.later, e.held, e.draft) = (None, None, None);
        match part {
            Part::Ruler => self.events_seek(&s, stage.at(x)),
            Part::Bar => {
                let (a, b) = self.wave.thumb(s.limits());
                let at = f64::from((x - hit.x) / hit.w);
                self.wave.whole = false;
                let inside = (a..b).contains(&at);
                grab.hold = Hold::Bar(if inside { at - a } else { (b - a) / 2. });
            }
            Part::Knob(k) => {
                self.wave.before = self.wave.strength;
                self.events.cross_before = self.events.cross.len;
                grab.hold = Hold::Knob(k);
            }
            Part::Marks => {
                self.editable()?;
                let Some((k, source, on)) = self.events_mark_near(&s, &stage, x) else {
                    self.events.mark = None;
                    if twice {
                        return self.events_pin(&s, at, None);
                    }
                    return Ok(());
                };
                let e = &s.events()[k];
                if twice {
                    return match on {
                        true => {
                            let w = Warp::of(e)?;
                            let i = w.markers().iter().position(|m| m.0 == source);
                            let i = i.context("Select a warp marker")?;
                            let step = vec![(vec![k], Op::Warp(vec![Edit::Remove(i)]))];
                            self.events_run(step, "Stretching", "Marker removed")
                        }
                        false => self.events_pin(&s, at, Some((k, source))),
                    };
                }
                grab.hold = Hold::Pin(source);
                grab.event = k;
            }
            _ => {
                let picks = self.events.picks.clone();
                let lane = self.events.lane;
                let zone = stage.touch(s.events(), &picks, lane, x + by, y);
                match self.events_take(&s, zone, &mut grab, twice, y)? {
                    Some(c) => changed = c,
                    None => return Ok(()),
                }
            }
        }
        self.events.grab = Some(grab);
        // The press itself has chosen something, and Esc leaves that so.
        base.chosen.clone_from(&self.events.picks);
        self.drag = Some(Drag {
            hit,
            x,
            y,
            base,
            changed,
        });
        Ok(())
    }
    /// Take hold of what is under the pointer. None if a click was all.
    fn events_take(
        &mut self,
        s: &Scene,
        zone: Zone,
        grab: &mut Grab,
        twice: bool,
        y: f32,
    ) -> Result<Option<bool>> {
        let m = self.midi.roll.mods;
        let lane = self.events.lane;
        let Some(k) = zone.event() else {
            if !m.shift && !m.ctrl {
                self.events.picks.clear();
            }
            self.events.point = None;
            self.events_put_cursor(s, grab.at);
            grab.picks = self.events.picks.clone();
            grab.hold = Hold::Band;
            return Ok(Some(false));
        };
        let body = matches!(zone, Zone::Body(_));
        if body && (m.shift || m.ctrl && !m.alt) && !lane.curved() {
            // One more, or one less.
            match self.events.picks.binary_search(&k) {
                Ok(i) => drop(self.events.picks.remove(i)),
                Err(i) => self.events.picks.insert(i, k),
            }
            self.events.point = None;
            self.events_say();
            return Ok(None);
        }
        grab.among = body && self.events.is_picked(k) && self.events.picks.len() > 1;
        if !self.events.is_picked(k) {
            self.events.picks = vec![k];
            self.events.point = None;
        }
        if body {
            self.events_put_cursor(s, grab.at);
        }
        self.events_say();
        self.editable()?;
        grab.picks = self.events.picks.clone();
        grab.event = k;
        grab.hold = match zone {
            Zone::Point(_, i) => {
                self.events.picks = vec![k];
                self.events.point = Some(i);
                Hold::Point(i)
            }
            Zone::Body(_) if lane.curved() => {
                self.events.picks = vec![k];
                let v = grab.stage.value(y);
                let points = self.events_with(s, k, self.events_snap(s, grab.at) as f64, Some((None, v)))?;
                let i = self.events.point.unwrap_or(0);
                self.events_draw(k, points)?;
                grab.hold = Hold::Point(i);
                return Ok(Some(true));
            }
            Zone::Body(_) if lane == Lane::Onsets => match self.events_onset_near(s, grab) {
                Some(o) => {
                    self.events.mark = Some(o);
                    Hold::Mark(o)
                }
                None if twice => {
                    let step = vec![(vec![k], Op::Onsets(Mark::Add(grab.at as u64)))];
                    self.events_run(step, "Listening", "Onset added")?;
                    return Ok(None);
                }
                None => {
                    self.events.mark = None;
                    return Ok(None);
                }
            },
            Zone::Body(_) if twice => {
                let at = self.events_snap(s, grab.at).max(0) as u64;
                let op = Op::Split(vec![at], self.events_auto());
                self.events_run(vec![(vec![k], op)], "Splitting", "Event split")?;
                return Ok(None);
            }
            Zone::Body(_) if m.ctrl && m.alt => Hold::Slide,
            Zone::Edge(_, left) if m.ctrl => {
                self.events.picks = vec![k];
                grab.picks = vec![k];
                Hold::Stretch(left)
            }
            Zone::Edge(_, left) => Hold::Trim(left),
            Zone::Top(_) => Hold::Gain,
            Zone::Fade(_, out) => Hold::Fade(out),
            _ => Hold::Move,
        };
        Ok(Some(false))
    }
    fn events_put_cursor(&mut self, s: &Scene, at: f64) {
        if !self.events_focused() {
            let at = self.events_snap(s, at) as f64 - s.c.offset as f64;
            let (a, b) = s.limits();
            self.wave.cursor = at.clamp(a, b);
        }
    }
    fn events_seek(&mut self, s: &Scene, at: f64) {
        let at = self.events_snap(s, at) as f64 - s.c.offset as f64;
        let t = at.clamp(0., (s.c.len - 1) as f64);
        self.wave.cursor = t;
        if matches!(s.place, Place::Clip(_)) {
            self.finish_write();
            self.cursor = s.c.start + t as u64;
        }
    }
    /// Show the events of the arrangement in the editor.
    pub(in crate::studio) fn events_open_editor(&mut self) -> Result<()> {
        let picks = self.events.picks.clone();
        self.action(Tab(Tab::Notes))?;
        self.events.focus = false;
        self.events_tidy();
        self.events.picks = picks;
        self.status = INTRO.into();
        Ok(())
    }
    fn events_onset_near(&self, s: &Scene, grab: &Grab) -> Option<u64> {
        let x = grab.stage.x(grab.at);
        let mut best: Option<(f32, u64)> = None;
        for (k, all) in self.events.onsets() {
            let Some(e) = s.events().get(k) else { continue };
            for o in all {
                let at = e.start + o.at;
                let far = (grab.stage.x(at as f64) - x).abs();
                if far <= REACH + 1. && best.is_none_or(|b| far < b.0) {
                    best = Some((far, at));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// The warp marker, or else the onset, of a chosen event near a pixel: the
    /// event, the frame in its audio, and whether it is a marker.
    fn events_mark_near(&self, s: &Scene, stage: &Stage, x: f32) -> Option<(usize, u64, bool)> {
        let mut best: Option<(f32, (usize, u64, bool))> = None;
        for &k in &self.events.picks {
            let Some(e) = s.events().get(k) else { continue };
            let Some(w) = &e.elastic else { continue };
            for m in w.markers() {
                let far = (stage.x(e.start as f64 + m.1 as f64) - x).abs();
                if far <= REACH + 1. && best.is_none_or(|b| far < b.0) {
                    best = Some((far, (k, m.0, true)));
                }
            }
        }
        if best.is_some() {
            return best.map(|b| b.1);
        }
        for (k, all) in self.events.onsets() {
            let Some(e) = s.events().get(k) else { continue };
            for o in all {
                let far = (stage.x((e.start + o.at) as f64) - x).abs();
                if far <= REACH + 1. && best.is_none_or(|b| far < b.0) {
                    let source = Warp::of(e).ok()?.source_at(o.at as f64).round() as u64;
                    best = Some((far, (k, source, false)));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// A warp marker for an event, on an onset or where the pointer is.
    fn events_pin(&mut self, s: &Scene, at: f64, onset: Option<(usize, u64)>) -> Result<()> {
        let within = |e: &Audio| e.start as f64 <= at && at < e.end() as f64;
        let (k, source) = match onset {
            Some(o) => o,
            None => {
                let mut own = self.events.picks.iter().copied();
                let k = own.find(|k| s.events().get(*k).is_some_and(within));
                let k = k.or_else(|| s.events().iter().rposition(within));
                let k = k.context("Choose an event first")?;
                let e = &s.events()[k];
                let from = at - e.start as f64;
                (k, Warp::of(e)?.source_at(from).round() as u64)
            }
        };
        let e = &s.events()[k];
        let to = e.start as f64 + Warp::of(e)?.time_of(source as f64).round();
        let edit = Edit::Pin(source, (s.zero() + to as i64).max(0) as u64);
        self.events.picks = vec![k];
        let done = say("Marker added   •   Drag it to stretch").to_string();
        self.events_run(vec![(vec![k], Op::Warp(vec![edit]))], "Stretching", done)
    }

    pub(in crate::studio) fn events_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(d) = self.drag.as_ref().filter(|d| is_event(d)) else {
            return false;
        };
        let moved = d.changed || (x - d.x).abs().max((y - d.y).abs()) >= 2.;
        // A hand that begins slowly still holds on.
        let Some(mut grab) = self.events.grab.take_if(|_| moved) else {
            return true;
        };
        grab.moved = true;
        let (base, dy, hit) = (d.base.clone(), d.y - y, d.hit);
        let result = self.events_drag(&grab, &base, (x, y), dy, hit);
        self.events.grab = Some(grab);
        match result {
            Ok(touched) => {
                if let Some(d) = &mut self.drag {
                    d.changed |= touched;
                }
            }
            Err(e) => self.status = said!("{e:#}", e),
        }
        true
    }
    /// True if the project changed.
    fn events_drag(
        &mut self,
        g: &Grab,
        base: &Revision,
        (x, y): (f32, f32),
        dy: f32,
        hit: Hit,
    ) -> Result<bool> {
        let t = &base.session.tracks[base.track];
        let (_, place) = self.events_host().context("Select an audio clip first")?;
        let c = t.lane.at_place(place).context("Select an audio clip first")?;
        let s = Scene {
            track: base.track,
            place,
            own: c.reel.is_some(),
            c: c.opened(),
        };
        let at = g.stage.at(x) + g.shift;
        let by = at - g.at;
        let fine = self.midi.roll.mods.shift;
        let e = s.events().get(g.event).cloned();
        let one = || e.clone().context("Choose an event first");
        let picks = g.picks.clone();
        // Where something that was at `from` goes, on the grid if that is on.
        let to = |a: &Self, from: u64| a.events_from(&s, from, from as f64 + by) - from as i64;
        match g.hold {
            Hold::Scrub => {
                self.events_seek(&s, g.stage.at(x));
                return Ok(false);
            }
            Hold::Bar(hold) => {
                let (a, b) = s.limits();
                let at = f64::from((x - hit.x) / hit.w) - hold;
                self.wave.start = a + at * (b - a);
                self.wave.clamp((a, b));
                return Ok(false);
            }
            Hold::Band => {
                let (a, b) = (at.min(g.at), at.max(g.at));
                self.events.band = Some((a, b));
                let within = |k: &usize| {
                    let e = &s.events()[*k];
                    (e.start as f64) < b && e.end() as f64 > a
                };
                let mut all: Vec<usize> = (0..s.events().len()).filter(within).collect();
                all.extend(&picks);
                all.sort_unstable();
                all.dedup();
                self.status = said!("{all} events chosen", all = all.len());
                self.events.picks = all;
                return Ok(false);
            }
            Hold::Knob(k) => {
                self.events_dial(k, base, dy / if fine { 20. } else { 4. })?;
            }
            Hold::Move => {
                let by = to(self, one()?.start);
                self.events_live(base, &vec![(picks, Op::Move(by))])?;
                self.events_say();
            }
            Hold::Trim(left) => {
                let e = one()?;
                let by = to(self, if left { e.start } else { e.end() });
                self.events_live(base, &vec![(picks, Op::Trim { left, by })])?;
                self.events_say();
            }
            Hold::Slide => {
                // The sound follows the hand.
                self.events_live(base, &vec![(picks, Op::Slide(-by.round() as i64))])?;
                let ms = by * 1000. / RATE as f64;
                self.status = said!("The audio moved {ms:+.0} ms inside its events", ms);
            }
            Hold::Gain => {
                self.events_dial(Dial::Gain, base, dy / if fine { 20. } else { 4. })?;
            }
            Hold::Fade(out) => {
                let e = one()?;
                let edge = if out { e.end() } else { e.start } as f64;
                let len = match out {
                    true => edge - at,
                    false => at - edge,
                };
                // Close to the edge is no fade at all.
                let least = 3. * g.stage.span / f64::from(g.stage.area.w);
                let len = if len < least { 0 } else { len.round() as u64 };
                let shape = if out { e.level.shape.1 } else { e.level.shape.0 };
                self.events_live(base, &vec![(picks, Op::Fade { out, len, shape })])?;
                let side = if out { "out" } else { "in" };
                let len = len.min(e.len) * 1000 / RATE as u64;
                self.status = said!("Fade {side} {len} ms   •   {shape}", side, len, shape = shape.name());
            }
            Hold::Stretch(left) => {
                let e = one()?;
                let edge = if left { e.start } else { e.end() };
                let by = to(self, edge);
                let to = (edge as i64 + by).max(0) as u64;
                let least = session::events::LEAST;
                let (a, b) = match left {
                    true => (to.min(e.end() - least.min(e.len)), e.end()),
                    false => (e.start, to.max(e.start + least)),
                };
                self.events.ghost = Some((a, b));
                self.events.later = Some((vec![(picks, Op::Stretch { left, by })], "Stretching"));
                let speed = e.len as f64 * 100. / (b - a).max(1) as f64;
                self.status = said!("Stretched to {speed:.1}% of its speed, the rest stays", speed);
            }
            Hold::Point(i) => {
                let v = g.stage.value(y);
                let v = if fine || self.midi.roll.mods.alt { v } else { self.events_level(v) };
                let at = self.events_snap(&s, at) as f64;
                let i = self.events.point.unwrap_or(i);
                let now = self.events_scene()?;
                let points = self.events_with(&now, g.event, at, Some((Some(i), v)))?;
                self.status = said!("{lane} {text}", lane = self.events.lane.name(), text = self.events.lane.text(v));
                self.events_draw(g.event, points)?;
            }
            Hold::Mark(from) => {
                let to = at.round().max(0.) as u64;
                self.events.mark = Some(to);
                let op = Op::Onsets(Mark::Move(from, to));
                self.events.later = Some((vec![(vec![g.event], op)], "Listening"));
                self.status = say("Onset moved").into();
            }
            Hold::Pin(source) => {
                let to = self.events_snap(&s, at);
                self.events.mark = Some(to.max(0) as u64);
                let edit = Edit::Pin(source, (s.zero() + to).max(0) as u64);
                let op = Op::Warp(vec![edit]);
                self.events.later = Some((vec![(vec![g.event], op)], "Stretching"));
                self.status = say("Marker moved").into();
            }
        }
        Ok(true)
    }
    /// Round values come easily: whole semitones, the middle, no change.
    fn events_level(&self, v: f32) -> f32 {
        let step = match self.events.lane {
            Lane::Pitch => 100. / (2. * GLIDE as f32),
            Lane::Formant => 100. / (2. * THROAT as f32),
            Lane::Setting(s) => return s.round(v),
            _ if (v - 0.5).abs() < 0.02 => return 0.5,
            _ => return v,
        };
        (v / step).round() * step
    }
    /// The pointer let go of what it held.
    pub(in crate::studio) fn events_let_go(&mut self) -> bool {
        let e = &mut self.events;
        (e.ghost, e.band) = (None, None);
        let Some(g) = e.grab.take() else { return false };
        if !matches!(g.hold, Hold::Pin(_) | Hold::Mark(_)) {
            e.mark = None;
        }
        if matches!(g.hold, Hold::Pin(_)) {
            e.mark = None;
        }
        // A plain click keeps only this one of several.
        if g.among && !g.moved && matches!(g.hold, Hold::Move) {
            e.picks = vec![g.event];
            self.events_say();
        }
        matches!(g.hold, Hold::Scrub)
    }
    pub(in crate::studio) fn events_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        if self.drag.is_some() {
            return Ok(());
        }
        if let Part::Do(k) = part {
            let back = |d: i8| -d;
            return self.events_command(match k {
                Key::Lane(d) => Key::Lane(back(d)),
                Key::Grid(d) => Key::Grid(back(d)),
                Key::Shape(d) => Key::Shape(back(d)),
                Key::Mode(d) => Key::Mode(back(d)),
                Key::Option(d) => Key::Option(back(d)),
                Key::Color(d) => Key::Color(back(d)),
                Key::Normalize(_) => Key::Normalize(true),
                Key::Slice(_) => Key::Slice(clip::Slices::Grid),
                Key::Delete(_) => Key::Delete(true),
                Key::Order(d) => Key::Order(!d),
                k => k,
            });
        }
        let s = self.events_scene()?;
        let stage = match part {
            Part::Area => self.events_stage(),
            Part::Clip(i, j) if (i, j) == (self.now.track, self.now.clip) => {
                let hit = self.hit(x, y).filter(|h| h.action == Action::Event(part));
                hit.and_then(|h| self.events_strip(&s.c, h))
            }
            _ => None,
        };
        let Some(stage) = stage else { return Ok(()) };
        let x = x + self.events_round(&s.c, &stage, x).1;
        let zone = stage.touch(s.events(), &self.events.picks, self.events.lane, x, y);
        match zone {
            Zone::Empty => Ok(()),
            Zone::Point(k, i) => {
                self.events.picks = vec![k];
                self.events.point = Some(i);
                self.events_command(Key::Delete(false))
            }
            Zone::Fade(k, out) => {
                self.events.picks = vec![k];
                self.events_command(Key::FadeShape(out))
            }
            zone => {
                if let Some(k) = zone.event().filter(|k| !self.events.is_picked(*k)) {
                    self.events.picks = vec![k];
                }
                self.events_command(Key::Mute)
            }
        }
    }
    /// Wheel over the editor. False if the pointer is elsewhere.
    pub(in crate::studio) fn events_wheel(&mut self, x: f32, y: f32, across: f32, up: f32) -> bool {
        let part = match self.hit(x, y).map(|h| h.action) {
            Some(Action::Event(p)) if !matches!(p, Part::Do(_) | Part::Knob(_) | Part::Clip(..)) => p,
            Some(Action::Carried(carried::Part::Area)) if self.events_shown() => Part::Area,
            _ => return false,
        };
        let Ok(s) = self.events_scene() else {
            return true;
        };
        if self.midi.roll.mods.shift || part == Part::Bar || across != 0. {
            self.wave.start += self.wave.span * f64::from(across - up) / 12.;
            self.wave.whole = false;
            self.wave.clamp(s.limits());
        } else if up != 0. {
            self.events_zoom(1.25f64.powf(f64::from(-up)), x);
        }
        true
    }
    pub(in crate::studio) fn events_limits(&self) -> Option<(f64, f64)> {
        self.events_scene().ok().map(|s| s.limits())
    }
    pub(in crate::studio) fn events_zoom(&mut self, factor: f64, x: f32) {
        self.view_keep(tools::Editor::Audio, true);
        if let (Ok(s), Some(stage)) = (self.events_scene(), self.events_stage()) {
            let at = stage.at(x) - s.c.offset as f64;
            self.wave.zoom(factor, at, s.limits());
        }
    }
    pub(in crate::studio) fn events_hover(&mut self, x: f32, y: f32) {
        self.events.hover = None;
        let Some(hit) = self.hit(x, y) else { return };
        let (stage, c) = match hit.action {
            Action::Event(Part::Area) => (self.events_stage(), self.events_scene().ok()),
            Action::Event(Part::Clip(i, j)) => {
                let t = self.now.session.tracks.get(i);
                let c = t.and_then(|t| t.lane.clips.get(j)).filter(|c| c.reel.is_some());
                let stage = c.and_then(|c| self.events_strip(c, hit));
                let scene = c.map(|c| Scene {
                    track: i,
                    place: Place::Clip(j),
                    c: c.clone(),
                    own: true,
                });
                (stage, scene)
            }
            _ => return,
        };
        let (Some(stage), Some(s)) = (stage, c) else { return };
        let here = self.events_host() == Some((s.track, s.place));
        let picks = if here { &self.events.picks[..] } else { &[] };
        let x = x + self.events_round(&s.c, &stage, x).1;
        let zone = stage.touch(s.events(), picks, self.events.lane, x, y);
        self.events.hover = Some((s.track, s.place, zone));
    }
    /// Shape of the pointer over events, or while it drags them.
    pub(in crate::studio) fn events_pointer(&self) -> Option<roll::Pointer> {
        use roll::Pointer::*;
        let held = self.drag.as_ref().map(|d| d.hit.action);
        let Some(Action::Event(part)) = held.or(self.hover) else {
            return None;
        };
        if let Some(g) = &self.events.grab {
            return Some(match g.hold {
                Hold::Knob(_) | Hold::Gain => Level,
                Hold::Point(_) | Hold::Move | Hold::Slide => Move,
                Hold::Scrub | Hold::Bar(_) => Hand,
                Hold::Band => Draw,
                _ => Resize,
            });
        }
        Some(match part {
            Part::Knob(_) => Level,
            Part::Do(_) | Part::Bar => Hand,
            Part::Ruler => Draw,
            Part::Marks => Resize,
            Part::Area | Part::Clip(..) => match self.events.hover.map(|h| h.2) {
                Some(Zone::Edge(..) | Zone::Fade(..)) => Resize,
                Some(Zone::Top(_)) => Level,
                Some(Zone::Body(_)) if self.events.lane.curved() => Draw,
                Some(Zone::Body(_) | Zone::Point(..)) => Move,
                _ if matches!(part, Part::Clip(..)) => Hand,
                _ => Draw,
            },
            Part::Keyboard => return None,
        })
    }
}
