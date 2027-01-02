// SPDX-License-Identifier: GPL-3.0-or-later
//! What the editors show: back to an earlier view, marked time as large as it
//! gets, a pull on a ruler that zooms, and the strip with the whole song.
//!
//! `view_keep` is told before a zoom, never after a scroll. Each editor has
//! views of its own.
use super::*;
use settings::Follow;

/// Views that are kept for the way back.
const KEPT: usize = 60;
/// How far a pull on a ruler goes up or down before it zooms.
const UPRIGHT: f32 = 7.;
/// Pixels of a pull that show half as much, or twice as much.
const DOUBLE: f32 = 48.;
/// Closest the arrangement gets, in frames.
const CLOSEST: u64 = 480;
/// Reach of the ends of the part in view on the strip.
const NEAR: f32 = 5.;

/// What an editor shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum View {
    Arrange { start: u64, span: u64, first: usize },
    Notes(roll::look::Look),
    Audio { start: f64, span: f64, whole: bool },
}
/// The clip a view belongs to: views of notes do not fit another clip.
type Owner = (usize, usize);

/// Earlier views of one editor.
#[derive(Default)]
struct Past {
    back: Vec<(Owner, View)>,
    ahead: Vec<(Owner, View)>,
    /// The last zoom was a step of several, so the next one belongs to it.
    run: bool,
}

/// The views of the editors and what changes them.
#[derive(Default)]
pub struct Views {
    past: [Past; 3],
    /// A ruler was pressed. It moves the playhead until the pull goes up or
    /// down.
    ruler: Option<Pull>,
    /// How to follow the playhead when that is switched on again.
    follow: Follow,
    /// The view was taken away from the playhead by hand.
    away: bool,
}
impl Views {
    pub(super) fn take_over(from: &Self) -> Self {
        Self {
            follow: from.follow,
            ..Self::default()
        }
    }
}

/// A pull on a ruler.
#[derive(Clone, Copy, Debug)]
pub(in crate::studio) struct Pull {
    editor: Editor,
    from: (f32, f32),
    /// Left edge and width of the time scale.
    scale: (f32, f32),
    view: View,
    /// Playhead, note cursor and audio cursor as they were.
    was: (u64, (u32, u8), Option<f64>, f64),
}
/// What of the strip is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::studio) enum Hold {
    Start,
    Middle,
    End,
}
/// A gesture that changes a view and nothing else.
#[derive(Clone, Copy, Debug)]
pub(in crate::studio) enum Grip {
    Ruler(Pull),
    Strip {
        hold: Hold,
        x: f32,
        /// Frames for a pixel.
        scale: f64,
        /// First frame and length of the view when the button went down.
        view: (u64, u64),
        before: View,
        moved: bool,
    },
}

fn place(e: Editor) -> usize {
    match e {
        Editor::Arrange | Editor::Curve | Editor::Lane => 0,
        Editor::Notes => 1,
        Editor::Audio => 2,
    }
}

impl Studio {
    // ----------------------------------------------------- earlier views

    fn view_owner(&self, e: Editor) -> Owner {
        match place(e) {
            0 => (0, 0),
            _ => (self.now.track, self.now.clip),
        }
    }
    fn view_now(&self, e: Editor) -> View {
        match place(e) {
            0 => View::Arrange {
                start: self.start,
                span: self.span,
                first: self.first,
            },
            1 => View::Notes(self.midi.roll.look_now()),
            _ => {
                let w = &self.wave;
                View::Audio {
                    start: w.start,
                    span: w.span,
                    whole: w.whole,
                }
            }
        }
    }
    fn view_put(&mut self, v: View) {
        match v {
            View::Arrange { start, span, first } => {
                let song = self.song();
                self.span = span.clamp(CLOSEST.min(song), song);
                self.start = start.min(song - self.span);
                self.first = first.min(self.last_row());
            }
            View::Notes(look) => {
                let area = self.roll_grid();
                self.midi.roll.look_back(look, area);
            }
            View::Audio { start, span, whole } => {
                self.wave_around(span, start, 0.);
                self.wave.whole = whole;
            }
        }
        self.hands.views.away = true;
    }
    /// Remember what an editor shows, before a zoom changes it. Steps of a
    /// `run` count as one zoom.
    pub(in crate::studio) fn view_keep(&mut self, e: Editor, run: bool) {
        let now = (self.view_owner(e), self.view_now(e));
        let past = &mut self.hands.views.past[place(e)];
        let more = run && past.run && past.back.last().is_some_and(|b| b.0 == now.0);
        past.run = run;
        past.ahead.clear();
        if more || past.back.last() == Some(&now) {
            return;
        }
        past.back.push(now);
        if past.back.len() > KEPT {
            past.back.remove(0);
        }
    }
    /// Show what the editor with the keys showed before the last zoom, or go
    /// forward again.
    pub fn view_back(&mut self, ahead: bool) -> Result<()> {
        self.tool_view_step(self.tool_editor(), ahead)
    }
    pub(super) fn tool_view_step(&mut self, e: Editor, ahead: bool) -> Result<()> {
        self.release()?;
        let now = (self.view_owner(e), self.view_now(e));
        let past = &mut self.hands.views.past[place(e)];
        past.run = false;
        let (from, to) = match ahead {
            true => (&mut past.ahead, &mut past.back),
            false => (&mut past.back, &mut past.ahead),
        };
        let found = loop {
            match from.pop() {
                Some(v) if v.0 == now.0 && v.1 != now.1 => break Some(v.1),
                Some(_) => {}
                None => break None,
            }
        };
        let view = found.context(if ahead { NO_LATER } else { NO_EARLIER })?;
        to.push(now);
        self.view_put(view);
        self.status = if ahead {
            say("The view after it").into()
        } else {
            say("The view before the last zoom").into()
        };
        Ok(())
    }
    /// Whether the arrangement has an earlier view.
    pub fn view_ready(&self) -> bool {
        let now = self.view_now(Editor::Arrange);
        self.hands.views.past[0].back.iter().any(|v| v.1 != now)
    }
    pub(in crate::studio) fn view_refusal(&self, ahead: bool) -> Option<&'static str> {
        let e = self.tool_editor();
        let now = (self.view_owner(e), self.view_now(e));
        let past = &self.hands.views.past[place(e)];
        let all = if ahead { &past.ahead } else { &past.back };
        let none = !all.iter().any(|v| v.0 == now.0 && v.1 != now.1);
        none.then_some(if ahead { NO_LATER } else { NO_EARLIER })
    }

    // -------------------------------------------------------------- range

    /// Fill the editor that has the keys with the marked time. Where a clip
    /// has nothing of it, the arrangement shows it.
    pub fn zoom_range(&mut self) -> Result<()> {
        self.release()?;
        let (a, b) = self.marked_span().context(NO_TIME)?;
        let what = "Zoomed to the marked time";
        match self.tool_editor() {
            Editor::Notes => {
                self.roll_sync();
                let roll = &self.midi.roll;
                let last = roll.ticks() as f64;
                if let Some((from, to)) = roll.range.filter(|r| r.0 < r.1 && r.0 < last) {
                    self.view_keep(Editor::Notes, false);
                    self.midi.roll.show_time(from, to);
                    self.status = what.into();
                    return Ok(());
                }
            }
            Editor::Audio => {
                let clip = self.wave_clip().map(|c| (c.start, c.end()));
                if let Some((start, end)) = clip.filter(|c| a < c.1 && b > c.0) {
                    let of = |f: u64| f.clamp(start, end) as f64 - start as f64;
                    let (from, to) = (of(a), of(b));
                    self.view_keep(Editor::Audio, false);
                    let room = (to - from) * 0.04;
                    self.wave_around(to - from + 2. * room, from - room, 0.);
                    self.status = what.into();
                    return Ok(());
                }
            }
            Editor::Arrange | Editor::Curve | Editor::Lane => {}
        }
        self.show_time(a, b);
        self.status = what.into();
        Ok(())
    }
    fn marked_span(&self) -> Option<(u64, u64)> {
        let lane = self.arrange.strands.mark.filter(|_| self.strands_ready());
        lane.or(self.arrange.range).filter(|r| r.0 < r.1)
    }
    pub(in crate::studio) fn zoom_range_refusal(&self) -> Option<&'static str> {
        self.marked_span().is_none().then_some(NO_TIME)
    }
    /// Time from `a` to `b` fills the arrangement, with a little around it.
    pub(in crate::studio) fn show_time(&mut self, a: u64, b: u64) {
        self.view_keep(Editor::Arrange, false);
        let room = ((b - a) / 40).max(1);
        let song = self.song();
        self.span = (b - a + 2 * room).max(CLOSEST).min(song);
        self.start = a.saturating_sub(room).min(song - self.span);
        self.hands.views.away = true;
    }

    // ----------------------------------------------------------- playhead

    pub fn keeping_up(&self) -> bool {
        self.prefs.set.follow != Follow::Off
    }
    /// Keep the playhead in view, or let the view stay where it is. How it is
    /// followed is a setting, and comes back as it was.
    pub fn follow_turn(&mut self) -> Result<()> {
        let was = self.prefs.set.follow;
        let to = match was {
            Follow::Off => self.hands.views.follow,
            _ => Follow::Off,
        };
        if was != Follow::Off {
            self.hands.views.follow = was;
        }
        self.prefer(|s| s.follow = to);
        self.hands.views.away = false;
        self.midi.roll.follow = true;
        self.status = match to {
            Follow::Off => say("The view stays where it is while the playhead moves").into(),
            Follow::Page => say("The playhead stays in view, page by page").into(),
            Follow::Smooth => say("The playhead stays in the middle of the view").into(),
        };
        if to != Follow::Off && self.play.is_some() {
            self.follow_playhead();
        }
        Ok(())
    }
    /// Whether the view was taken elsewhere by hand while the playhead moves.
    /// That ends when they meet again.
    pub(in crate::studio) fn view_away(&mut self) -> bool {
        if matches!(self.hands.stroke, Some(Stroke::View(_))) {
            return true;
        }
        let seen = (self.start..self.start + self.span).contains(&self.cursor);
        self.hands.views.away &= !seen;
        self.hands.views.away
    }
    /// A new start of the playhead takes the view along again.
    pub(super) fn views_tick(&mut self) {
        if self.play.is_none() {
            self.hands.views.away = false;
        }
    }

    // ------------------------------------------------------------- rulers

    /// Remember what a press on a ruler is about to change.
    pub(super) fn ruler_press(&mut self, a: Action, x: f32, y: f32) {
        self.hands.views.ruler = None;
        let (editor, scale) = match a {
            Seek => match self.ruler() {
                Some(h) => (Editor::Arrange, (h.x, h.w)),
                None => return,
            },
            Roll(roll::Part::Ruler) => {
                let area = self.roll_grid();
                (Editor::Notes, (area.x, area.w))
            }
            Wave(clip::Part::Ruler) | Action::Event(events::Part::Ruler) => {
                let area = self.wave_area();
                (Editor::Audio, (area.x, area.w))
            }
            _ => return,
        };
        let roll = &self.midi.roll;
        self.hands.views.ruler = Some(Pull {
            editor,
            from: (x, y),
            scale: (scale.0, scale.1.max(1.)),
            view: self.view_now(editor),
            was: (self.cursor, roll.cursor, roll.playhead, self.wave.cursor),
        });
    }
    /// A pull that goes up or down zooms, and gives the playhead back.
    pub(super) fn ruler_pulled(&mut self, x: f32, y: f32) -> Option<Stroke> {
        let p = self.hands.views.ruler?;
        let (dx, dy) = (x - p.from.0, y - p.from.1);
        if dy.abs() < UPRIGHT || dy.abs() < dx.abs() * 1.5 {
            if dx.abs() > 2. * UPRIGHT {
                // This one moves the playhead until it ends.
                self.hands.views.ruler = None;
            }
            return None;
        }
        self.hands.views.ruler = None;
        self.drag = None;
        self.events_let_go();
        self.wave_let_go();
        self.playhead_back(&p);
        self.view_keep(p.editor, false);
        Some(Stroke::View(Grip::Ruler(p)))
    }
    pub(super) fn ruler_done(&mut self) {
        self.hands.views.ruler = None;
    }
    fn playhead_back(&mut self, p: &Pull) {
        self.cursor = p.was.0;
        (self.midi.roll.cursor, self.midi.roll.playhead) = (p.was.1, p.was.2);
        self.wave.cursor = p.was.3;
    }

    // -------------------------------------------------------------- strip

    /// The time that the strip with the whole song shows.
    pub fn strip_end(&self) -> u64 {
        let end = self.now.session.end();
        end.max(self.start + self.span).max(1)
    }
    /// What of the strip lies at a place.
    fn strip_hold(&self, hit: Hit, x: f32) -> (Hold, bool) {
        let scale = self.strip_end() as f64 / hit.w.max(1.) as f64;
        let at = |f: u64| hit.x + (f as f64 / scale) as f32;
        let (a, b) = (at(self.start), at(self.start + self.span));
        let wide = b - a >= 4. * NEAR;
        let hold = match () {
            () if wide && (x - a).abs() <= NEAR => Hold::Start,
            () if wide && (x - b).abs() <= NEAR => Hold::End,
            () => Hold::Middle,
        };
        let beside = x < a.min(b - NEAR) || x > b.max(a + NEAR);
        (hold, beside && hold == Hold::Middle)
    }
    pub(super) fn strip_pointer(&self) -> Option<roll::Pointer> {
        let (x, y) = self.hands.at;
        let strip = Action::Hand(Part::Strip);
        if self.hover != Some(strip) {
            return None;
        }
        let hit = self.hit(x, y).filter(|h| h.action == strip)?;
        Some(match self.strip_hold(hit, x) {
            (Hold::Middle, _) => roll::Pointer::Hand,
            _ => roll::Pointer::Resize,
        })
    }
    /// A press on the strip: hold an end of the part in view, or all of it.
    /// Beside it, it comes to the pointer first. Two clicks show everything.
    pub(super) fn range_press(&mut self, hit: Hit, x: f32) {
        let twice = self.wave.twice();
        self.wave_clicks(1);
        if twice {
            self.view_keep(Editor::Arrange, false);
            (self.start, self.span) = (0, self.song());
            self.hands.views.away = true;
            self.status = say("The whole song").into();
            return;
        }
        let before = self.view_now(Editor::Arrange);
        let scale = self.strip_end() as f64 / hit.w.max(1.) as f64;
        let (hold, moved) = self.strip_hold(hit, x);
        if moved {
            self.view_keep(Editor::Arrange, false);
            let to = ((x - hit.x).max(0.) as f64 * scale) as u64;
            let last = self.song().saturating_sub(self.span);
            self.start = to.saturating_sub(self.span / 2).min(last);
            self.hands.views.away = true;
        }
        self.hands.stroke = Some(Stroke::View(Grip::Strip {
            hold,
            x,
            scale,
            view: (self.start, self.span),
            before,
            moved,
        }));
    }
    /// The wheel on the strip: up shows less, around the time pointed at.
    pub(in crate::studio) fn strip_wheel(&mut self, hit: Hit, x: f32, up: f32) {
        self.view_keep(Editor::Arrange, true);
        let scale = self.strip_end() as f64 / hit.w.max(1.) as f64;
        let at = (x - hit.x) as f64 * scale;
        let share = ((at - self.start as f64) / self.span.max(1) as f64).clamp(0., 1.);
        let at = self.start as f64 + share * self.span as f64;
        self.time_scale(1.5f64.powf(-up as f64), at, share);
    }
    /// Show more or less time, with `at` staying at its share of the view.
    fn time_scale(&mut self, factor: f64, at: f64, share: f64) {
        let song = self.song();
        self.span = ((self.span as f64 * factor).round() as u64).clamp(CLOSEST.min(song), song);
        let start = (at - share * self.span as f64).max(0.);
        self.start = (start.round() as u64).min(song - self.span);
        self.hands.views.away = true;
    }

    // ----------------------------------------------------------- gestures

    pub(super) fn view_stroke(&mut self, grip: &mut Grip, x: f32, y: f32) {
        match grip {
            Grip::Ruler(p) => {
                let factor = 2f64.powf(-((y - p.from.1) / DOUBLE) as f64);
                let (left, wide) = p.scale;
                let share = ((p.from.0 - left) / wide).clamp(0., 1.) as f64;
                let to = ((x - left) / wide).clamp(0., 1.) as f64;
                match p.view {
                    View::Arrange { start, span, .. } => {
                        let at = start as f64 + share * span as f64;
                        self.span = span;
                        self.time_scale(factor, at, to);
                    }
                    View::Notes(look) => {
                        let at = look.start + share * look.span;
                        self.midi.roll.look_around(look.span * factor, at, to);
                    }
                    View::Audio { start, span, .. } => {
                        let at = start + share * span;
                        self.wave_around(span * factor, at, to);
                    }
                }
            }
            Grip::Strip {
                hold,
                x: from,
                scale,
                view: (start, span),
                before: _,
                moved,
            } => {
                let by = (x - *from) as f64 * *scale;
                if !*moved && (x - *from).abs() < 2. {
                    return;
                }
                if !*moved {
                    self.view_keep(Editor::Arrange, false);
                    *moved = true;
                }
                let song = self.song();
                let least = CLOSEST.min(song);
                let (first, last) = (*start, *start + *span);
                let to = |f: u64| (f as f64 + by).max(0.) as u64;
                let (a, b) = match hold {
                    Hold::Start => (to(first).min(last.saturating_sub(least)), last),
                    Hold::End => (
                        first,
                        to(last).clamp(first + least, song.max(first + least)),
                    ),
                    Hold::Middle => {
                        let a = to(first).min(song.saturating_sub(*span));
                        (a, a + *span)
                    }
                };
                self.span = (b - a).clamp(least, song);
                self.start = a.min(song - self.span);
                self.hands.views.away = true;
            }
        }
    }
    /// Let go in the middle: the view is what it was.
    pub(super) fn view_undone(&mut self, grip: Grip) {
        let view = match grip {
            Grip::Ruler(p) => p.view,
            Grip::Strip { before, .. } => before,
        };
        self.view_put(view);
    }
}
const NO_EARLIER: &str = "No earlier view of this editor. Zoom first";
const NO_LATER: &str = "This is the latest view of this editor";
const NO_TIME: &str = "Mark time first";
