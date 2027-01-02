// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools on an audio clip without events of its own: time, fades and
//! envelopes drawn by hand, cuts, and the eraser for points and warp markers.
//! Clips with events are in `tools/events.rs`.
use super::super::tools::{Stroke as Any, Tool};
use super::*;
use std::collections::BTreeMap;

pub struct Stroke {
    pub tool: Tool,
    second: bool,
    /// Clip times on the grid.
    pub from: f64,
    pub to: f64,
    last: (f32, f32),
    /// Heights that were drawn, by clip time.
    drawn: BTreeMap<u64, f32>,
    /// Points or markers that go.
    gone: Vec<u64>,
    base: Revision,
}

impl Studio {
    pub(in crate::studio) fn wave_tool(
        &mut self,
        hit: Hit,
        tool: Tool,
        second: bool,
        x: f32,
        y: f32,
    ) -> Result<()> {
        if matches!(hit.action, Action::Event(_)) {
            return self.events_tool(hit, tool, second, x, y);
        }
        self.focus_panel();
        if tool != Tool::Time {
            self.editable()?;
        }
        self.hands.marking = tool == Tool::Time;
        let s = self.wave_scene()?;
        let t = self.wave.frame(self.wave_area()).time(x);
        let at = self.wave_snap(&s.c, t);
        let mut stroke = Stroke {
            tool,
            second,
            from: at,
            to: at,
            last: (x, y),
            drawn: BTreeMap::new(),
            gone: vec![],
            base: self.now.clone(),
        };
        self.wave_stroke(&mut stroke, x, y);
        self.hands.stroke = Some(Any::Wave(stroke));
        Ok(())
    }
    pub(in crate::studio) fn wave_stroke(&mut self, s: &mut Stroke, x: f32, y: f32) {
        if let Err(e) = self.wave_follow(s, x, y) {
            self.status = said!("{e:#}", e);
        }
        s.last = (x, y);
    }
    fn wave_follow(&mut self, s: &mut Stroke, x: f32, y: f32) -> Result<()> {
        let clip = |r: &Revision| r.session.tracks[r.track].lane.clips[r.clip].clone();
        let c = clip(&s.base);
        let f = self.wave.frame(self.wave_area());
        let len = c.len as f64;
        s.to = self.wave_snap(&c, f.time(x));
        let (dx, dy) = (x - s.last.0, y - s.last.1);
        let count = (dx.hypot(dy) / 2.).ceil().clamp(1., 1000.);
        let way = (0..=count as i32).map(|k| {
            let t = k as f32 / count;
            (s.last.0 + dx * t, s.last.1 + dy * t)
        });
        match s.tool {
            Tool::Pointer | Tool::Audition | Tool::Spray => {}
            Tool::Time => {
                let (a, b) = (
                    s.from.min(s.to).clamp(0., len),
                    s.from.max(s.to).clamp(0., len),
                );
                let (a, b) = (c.start + a as u64, c.start + b as u64);
                self.arrange.range = (a < b).then_some((a, b));
                self.arrange.mark_on(Some(vec![self.now.track]));
                self.arrange.on = arrange::On::Time;
                let secs = (b - a) as f64 / RATE as f64;
                self.status = said!("{secs:.3} s marked, here and in the arrangement", secs);
            }
            Tool::Pencil if self.wave.lane == Lane::Warp => {
                let rising = s.from < len / 2.;
                let to = s.to.clamp(0., len);
                let fade = if rising { to } else { len - to } as u64;
                let mut next = c;
                super::super::edit::set_fade(&mut next, rising, fade);
                self.wave_edit(|c| *c = next);
                let side = if rising { "in" } else { "out" };
                self.status = said!("Fade {side} {what} ms", side, what = fade * 1000 / RATE as u64);
            }
            Tool::Pencil => {
                for (x, y) in way {
                    let at = self.wave_snap(&c, f.time(x)).clamp(0., len - 1.);
                    let v = value_at(self.wave.lane, 1. - (y - f.area.y) / f.area.h);
                    s.drawn.insert(at as u64, v);
                }
                ensure!(s.drawn.len() <= MAX_POINTS, "Too many points");
                self.now = s.base.clone();
                self.wave.draft = None;
                self.wave_drawn(s)?;
                self.status = said!("{drawn} points drawn", drawn = s.drawn.len());
            }
            Tool::Knife => {
                let n = self.wave_knife(s, &c).len();
                self.status = said!("{n} cuts", n);
            }
            Tool::Eraser if s.second => {
                self.status = say("This part goes from the clip").into();
            }
            Tool::Eraser => {
                let w = self.wave.settled(&c)?;
                let points = self.wave.points(&c, &w);
                for (x, y) in way {
                    let found = match self.wave.lane {
                        Lane::Warp => self.wave.touch(&f, &w, x),
                        _ => {
                            let i = self.wave.near_point(&f, &points, x, y);
                            i.map(|i| i as u64)
                        }
                    };
                    if let Some(k) = found.filter(|k| !s.gone.contains(k)) {
                        s.gone.push(k);
                    }
                }
                let what = if self.wave.lane == Lane::Warp {
                    "markers"
                } else {
                    "points"
                };
                self.status = said!("{gone} {what} to delete", gone = s.gone.len(), what);
            }
        }
        Ok(())
    }
    /// The envelope with what was drawn in place of what was there.
    fn wave_drawn(&mut self, s: &Stroke) -> Result<()> {
        let scene = self.wave_scene()?;
        let first = s.drawn.keys().next().copied().unwrap_or(0) as f64;
        let last = s.drawn.keys().last().copied().unwrap_or(0) as f64;
        let outside = |t: f64| t < first - 0.5 || t > last + 0.5;
        match self.wave.lane {
            Lane::Warp => Ok(()),
            Lane::Gain => {
                let off = scene.c.offset;
                let mut all = scene.c.level.envelope.clone();
                all.retain(|p| outside(p.0 as f64 - off as f64));
                all.extend(
                    s.drawn
                        .iter()
                        .map(|(t, v)| (off + t, v.clamp(0., MAX_POINT))),
                );
                all.sort_by_key(|p| p.0);
                ensure!(all.len() <= MAX_POINTS, "Too many points");
                self.wave_edit(|c| c.level.envelope = all);
                Ok(())
            }
            Lane::Pitch => {
                let w = &scene.w;
                let mut all = w.bend().to_vec();
                all.retain(|p| outside(w.time_of(p.0 as f64)));
                let cents = |v: &f32| (v.round() as i32).clamp(-MAX_CENTS, MAX_CENTS);
                let new = s.drawn.iter();
                all.extend(new.map(|(t, v)| (w.source_at(*t as f64).round() as u64, cents(v))));
                all.sort_by_key(|p| p.0);
                all.dedup_by_key(|p| p.0);
                let edit = Edit::Bend(all);
                let next = w.preview(&edit, scene.c.start, &self.now.session)?;
                self.wave.draft = Some((next, edit));
                Ok(())
            }
        }
    }
    /// Frames of the song where a knife cuts the clip.
    fn wave_knife(&self, s: &Stroke, c: &Audio) -> Vec<u64> {
        let song = |t: f64| (c.start as f64 + t).max(0.) as u64;
        let (a, b) = (song(s.from.min(s.to)), song(s.from.max(s.to)));
        let inside = |t: &u64| c.start < *t && *t < c.end();
        let all = match s.second && a < b {
            true => self
                .now
                .session
                .step_lines((a.saturating_sub(1), b + 1), self.wave_grid()),
            false => vec![song(s.to)],
        };
        all.into_iter().filter(inside).collect()
    }
    /// The parts of a stroke that the drawing marks: clip times, and whether
    /// they are lines to cut at.
    pub fn wave_mark(&self) -> Option<(Vec<f64>, bool)> {
        let c = self.wave_clip()?;
        match &self.hands.stroke {
            Some(Any::Wave(s)) if s.tool == Tool::Knife => {
                let of = |t: u64| t as f64 - c.start as f64;
                Some((self.wave_knife(s, c).into_iter().map(of).collect(), true))
            }
            Some(Any::Wave(s)) if s.tool == Tool::Eraser && s.second => {
                Some((vec![s.from.min(s.to), s.from.max(s.to)], false))
            }
            _ => None,
        }
    }
    pub(in crate::studio) fn wave_undone(&mut self, s: Stroke) {
        self.wave.draft = None;
        self.now = s.base;
    }
    pub(in crate::studio) fn wave_done(&mut self, s: Stroke) -> Result<()> {
        let (track, clip) = (s.base.track, s.base.clip);
        let c = s.base.session.tracks[track].lane.clips[clip].clone();
        match s.tool {
            Tool::Pointer | Tool::Audition | Tool::Spray => Ok(()),
            Tool::Time => {
                if self.arrange.range.is_none() {
                    self.arrange.on = arrange::On::Clips;
                    self.wave_seek(&c, s.to);
                }
                Ok(())
            }
            Tool::Pencil => {
                if let Some((_, edit)) = self.wave.draft.take() {
                    let done = "Pitch envelope drawn   •   Ctrl+Z to undo";
                    return self.wave_warp(edit, "Bending", done);
                }
                let now = &self.now.session.tracks[track].lane.clips[clip];
                if *now == c {
                    return Ok(());
                }
                let done = match self.wave.lane {
                    Lane::Warp => "Fade drawn",
                    _ => "Envelope drawn",
                };
                self.wave_commit(s.base, done)
            }
            Tool::Knife => {
                let cuts = self.wave_knife(&s, &c);
                self.tool_cut(&[track], &cuts)
            }
            Tool::Eraser if s.second => {
                let song = |t: f64| c.start + t.clamp(0., c.len as f64) as u64;
                let range = (song(s.from.min(s.to)), song(s.from.max(s.to)));
                ensure!(range.0 < range.1, "Drag over the part that should go");
                self.tool_rub(&[track], range)
            }
            Tool::Eraser => self.wave_erase(s.gone),
        }
    }
    /// Take points of an envelope, or warp markers, away together.
    fn wave_erase(&mut self, mut gone: Vec<u64>) -> Result<()> {
        if gone.is_empty() {
            self.status = say("Nothing to erase here").into();
            return Ok(());
        }
        let s = self.wave_scene()?;
        gone.sort_unstable();
        let keep = |i: usize| gone.binary_search(&(i as u64)).is_err();
        self.wave.point = None;
        match self.wave.lane {
            Lane::Gain => {
                let base = self.now.clone();
                let all = s.c.level.envelope.iter().enumerate();
                let left = all.filter(|p| keep(p.0)).map(|p| *p.1).collect();
                self.wave_edit(|c| c.level.envelope = left);
                self.wave_commit(base, "Points removed")
            }
            Lane::Pitch => {
                let all = s.w.bend().iter().enumerate();
                let left = all.filter(|p| keep(p.0)).map(|p| *p.1).collect();
                self.wave_warp(Edit::Bend(left), "Bending", "Points removed")
            }
            Lane::Warp => {
                self.wave.marker = None;
                let mut edits = vec![];
                for source in gone.iter().rev() {
                    edits.push(Edit::Remove(self.wave_marker_number(*source)?));
                }
                let (track, clip) = (self.now.track, self.now.clip);
                self.wave_submit(Task {
                    work: Box::new(move |s, progress| {
                        let done = s.warped(track, clip, &edits, progress)?;
                        Ok(Box::new(move |r: &mut Revision| r.session.adopt(done)))
                    }),
                    doing: "Stretching",
                    done: say("Markers removed   •   Ctrl+Z to undo").into(),
                    shown: None,
                    tempo: None,
                })
            }
        }
    }
    /// The tool at the cursor of the editor.
    pub(in crate::studio) fn wave_use(&mut self, tool: Tool, second: bool) -> Result<()> {
        if self.events_shown() || self.events_focused() {
            return self.events_use(tool, second);
        }
        let s = self.wave_scene()?;
        let (track, t) = (self.now.track, self.wave.cursor);
        let at = (s.c.start as f64 + t).round() as u64;
        match tool {
            Tool::Pointer => {
                let points = self.wave.points(&s.c, &s.w);
                let far = |p: &(f64, f32)| (p.0 - t).abs();
                let near =
                    (0..points.len()).min_by(|a, b| far(&points[*a]).total_cmp(&far(&points[*b])));
                self.wave.point = Some(near.context("Choose the gain or pitch envelope first")?);
                Ok(())
            }
            Tool::Time => {
                let Some(from) = self.hands.began.take().filter(|f| *f != at) else {
                    self.hands.began = Some(at);
                    self.status =
                        say("Marking begins here   •   Move the cursor and use the tool again").into();
                    return Ok(());
                };
                self.arrange.range = Some((from.min(at), from.max(at)));
                self.arrange.mark_on(Some(vec![track]));
                self.arrange.on = arrange::On::Time;
                self.status = say("Time marked, here and in the arrangement").into();
                Ok(())
            }
            Tool::Pencil if second => self.wave_use(Tool::Eraser, false),
            Tool::Pencil if self.wave.lane == Lane::Warp => {
                let base = self.now.clone();
                let rising = t < s.c.len as f64 / 2.;
                let len = if rising { t } else { s.c.len as f64 - t } as u64;
                self.wave_edit(|c| super::super::edit::set_fade(c, rising, len));
                self.wave_commit(base, "Fade drawn")
            }
            Tool::Pencil => self.wave_command(Key::Add),
            Tool::Knife if !second => self.tool_cut(&[track], &[at]),
            Tool::Knife => {
                let span = (s.c.start, s.c.end());
                let range = self.arrange.range.unwrap_or(span);
                let range = (range.0.max(span.0), range.1.min(span.1));
                let cuts = self.now.session.step_lines(range, self.wave_grid());
                self.tool_cut(&[track], &cuts)
            }
            Tool::Eraser if second => {
                let range = self.arrange.range.context("Mark some time first")?;
                self.tool_rub(&[track], range)
            }
            Tool::Eraser => self.wave_command(Key::Remove),
            Tool::Audition | Tool::Spray => Ok(()),
        }
    }
}
