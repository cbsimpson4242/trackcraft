// SPDX-License-Identifier: GPL-3.0-or-later
//! Stretching clips by an edge. The edge that is moved stays under the pointer,
//! and all chosen clips get longer or shorter by the same factor, each from its
//! own other edge. Sound is stretched in the mode of its clip, exactly as the
//! Clip page does it, and notes are spread with everything that they carry.
use super::*;
use session::elastic::{Done, Edit};

/// Notes are counted in parts of a tick, so that an edge off the grid lands
/// where the pointer is.
const PARTS: f64 = 64.;
/// Most and least that one drag does.
const MOST: u64 = 64;

/// How much longer clips get, as a fraction in lowest terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factor {
    num: u64,
    den: u64,
}
impl Factor {
    pub fn new(num: u64, den: u64) -> Self {
        let (mut num, mut den) = (num.max(1), den.max(1));
        (num, den) = (num.min(den.saturating_mul(MOST)), den.min(num.saturating_mul(MOST)));
        let (mut a, mut b) = (num, den);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        Self {
            num: num / a,
            den: den / a,
        }
    }
    pub fn value(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    /// So many frames after it.
    pub fn of(self, frames: u64) -> u64 {
        let x = u128::from(frames) * u128::from(self.num) + u128::from(self.den) / 2;
        (x / u128::from(self.den)) as u64
    }
    /// The same for the notes of a clip, which count in 32 bits.
    fn short(self) -> (u32, u32) {
        let over = (self.num.max(self.den) >> 32) as u32;
        let by = 32 - over.leading_zeros();
        ((self.num >> by).max(1) as u32, (self.den >> by).max(1) as u32)
    }
    pub fn label(self) -> String {
        let text = told!("{value:.3}", value = self.value());
        let text = text.trim_end_matches('0').trim_end_matches('.');
        format!("\u{d7}{text}")
    }
}

/// Clips that are being stretched, for the drawing.
pub struct Stretching {
    pub label: String,
    /// The edge that is held, on this track.
    pub edge: (usize, u64),
    /// Track, start and end of what is not shown yet, since its sound is made
    /// when the edge is let go.
    pub later: Vec<(usize, u64, u64)>,
}

/// What an edge that goes to another place means for the clip that it is of.
fn factor(s: &Session, at: (usize, usize), left: bool, by: i64) -> Result<Factor> {
    let t = s.tracks.get(at.0).context("Select a clip first")?;
    let c = t.lane.clips.get(at.1).context("Select a clip first")?;
    let (a, b) = match left {
        true => (c.start.saturating_add_signed(by), c.end()),
        false => (c.start, c.end().saturating_add_signed(by)),
    };
    ensure!(a < b, "This clip would be too short");
    if !t.keys(c) {
        return Ok(Factor::new(b - a, c.len));
    }
    let map = s.sections();
    let beat = |x: u64| session::tempo::beat(&map, x as f64);
    let ticks = |a: u64, b: u64| ((beat(b) - beat(a)) * PPQ as f64 * PARTS).round() as u64;
    Ok(Factor::new(ticks(a, b), ticks(c.start, c.end())))
}
/// Notes with their curves, and the clips that they are linked to.
fn spread(s: &mut Session, clips: &[(usize, usize)], k: Factor, left: bool) -> Result<()> {
    let (num, den) = k.short();
    for &(i, j) in clips {
        let c = &s.tracks[i].lane.clips[j];
        let (start, end) = (c.start, c.end());
        s.scale_clips_along(&[(i, j)], num, den)?;
        if left {
            // As many beats ahead of its end as it is long now.
            let map = s.sections();
            let beat = |x: u64| session::tempo::beat(&map, x as f64);
            let from = beat(end) - (beat(end) - beat(start)) * k.value();
            ensure!(from > -1e-6, "There is no room before the start of the song");
            let to = session::tempo::place(&map, from.max(0.)).round() as i64;
            back(s, (i, j), to - start as i64)?;
        }
    }
    Ok(())
}
fn back(s: &mut Session, at: (usize, usize), by: i64) -> Result<()> {
    if by != 0 {
        s.move_clips_along(&[at], by, Some, false)?;
    }
    Ok(())
}
/// Put finished sound in place. The work does it on its own copy, clip by clip,
/// and the project gets the same in the same order.
fn settle(s: &mut Session, at: (usize, usize), done: Done, left: bool) -> Result<()> {
    let end = s.tracks[at.0].lane.clips[at.1].end();
    s.adopt_along(done, at, false)?;
    if left {
        let now = s.tracks[at.0].lane.clips[at.1].end();
        back(s, at, end as i64 - now as i64)?;
    }
    Ok(())
}
impl Pull {
    /// The same edit on a copy, as far as it is there at once.
    pub(super) fn preview(&self, left: bool, by: i64) -> Result<Session> {
        let k = factor(&self.base, self.at, left, by)?;
        let mut next = self.base.clone();
        let (notes, sound) = kinds_of(&next, &self.clips);
        for &(i, j) in &sound {
            let c = &next.tracks[i].lane.clips[j];
            let len = k.of(c.len);
            ensure!(!left || len <= c.end(), "There is no room before the start of the song");
            // Say what cannot be done while there is a choice.
            if c.reel.is_none() {
                next.warp_of(c)?.preview(&Edit::Length(len), c.start, &next)?;
            }
        }
        spread(&mut next, &notes, k, left)?;
        Ok(next)
    }
}
fn kinds_of(s: &Session, clips: &[(usize, usize)]) -> (Picked, Picked) {
    let notes = |c: &(usize, usize)| !s.tracks[c.0].sound_at(c.1);
    clips.iter().copied().partition(notes)
}

impl Studio {
    /// Stretch clips by moving an edge of one of them by so many frames.
    pub(super) fn clips_stretch(
        &mut self,
        clips: Picked,
        at: (usize, usize),
        left: bool,
        by: i64,
    ) -> Result<()> {
        self.editable()?;
        if by == 0 {
            return Ok(());
        }
        let song = self.now.session.phrased()?;
        let k = factor(&song, at, left, by)?;
        let (notes, sound) = kinds_of(&song, &clips);
        let label = told!("Stretch {count} {what}", count = count(clips.len(), "clip"), what = k.label());
        if sound.is_empty() {
            self.arrange_change(&label, |s| spread(s, &notes, k, left))?;
            self.status = said!("{label}   •   Ctrl+Z to undo", label);
            return Ok(());
        }
        ensure!(
            !self.wave.working(),
            "Wait until the audio before this is stretched   •   Esc cancels it"
        );
        if let &[one] = &sound[..] {
            (self.now.track, self.now.clip) = one;
            let again = move |a: &mut Self| a.clips_stretch(clips, at, left, by);
            if self.print_first(bounce::After::Stays, session::bounce::Tail::None, again)? {
                return Ok(());
            }
        }
        let lanes = &self.now.session.tracks;
        let about = sound.iter().filter_map(|&(i, j)| Some((i, lanes[i].lane.clips.get(j)?.clone())));
        self.stretch_about(about.collect());
        let work = move |s: &Session, progress: &Progress| {
            let (mut new, mut all) = (s.clone(), vec![]);
            for at in sound {
                let len = new.tracks[at.0].lane.clips[at.1].len;
                let edit = [Edit::Length(k.of(len))];
                let make = |s: &Session| s.warped(at.0, at.1, &edit, progress);
                let done = make(&new)?;
                all.push((at, done.clone()));
                settle(&mut new, at, done, left)?;
            }
            spread(&mut new, &notes, k, left)?;
            let apply = move |r: &mut Revision| {
                for (at, done) in all {
                    settle(&mut r.session, at, done, left)?;
                }
                spread(&mut r.session, &notes, k, left)
            };
            Ok(Box::new(apply) as clip::Apply)
        };
        self.wave_submit(clip::Task {
            work: Box::new(work),
            doing: "Stretching",
            done: told!("{label}   •   Ctrl+Z to undo", label),
            shown: None,
            tempo: None,
        })
    }
    /// With Alt the handle of a fade that sits at an edge is part of the edge,
    /// since nearly half of it would mark time otherwise.
    pub(in crate::studio) fn edge_hit(&self, h: Hit) -> Hit {
        let edge = match h.action {
            FadeIn(i, j) => Left(i, j),
            FadeOut(i, j) => Right(i, j),
            _ => return h,
        };
        let mods = self.midi.roll.mods;
        let pointer = self.tool_of(tools::Editor::Arrange) == Some(tools::Tool::Pointer);
        if !pointer || !mods.alt || mods.ctrl {
            return h;
        }
        let there = |e: &&Hit| e.action == edge && h.x < e.x + e.w && e.x < h.x + h.w;
        self.hits.iter().rev().find(there).copied().unwrap_or(h)
    }
    /// The pointer rests on a handle while Alt goes down or up.
    pub(in crate::studio) fn edge_hover(&mut self) {
        let end = |a| matches!(a, Left(..) | Right(..) | FadeIn(..) | FadeOut(..));
        if self.drag.is_none() && self.hover.is_some_and(end) {
            let (x, y) = self.hands.at;
            if let Some(h) = self.hit(x, y).filter(|h| end(h.action)) {
                self.hover = Some(self.edge_hit(h).action);
            }
        }
    }
    /// Escape while an edge or the content of a clip is pulled, also with the
    /// key held that the pull began with.
    pub(in crate::studio) fn pull_cancel(&mut self) -> bool {
        let pulled = self.arrange.pull.is_some() && self.arrange_cancel();
        if pulled {
            self.status = say("Cancelled. Nothing changed").into();
        }
        pulled
    }
    /// What the pointer is stretching.
    pub fn clips_stretching(&self) -> Option<Stretching> {
        let p = self.arrange.pull.as_ref()?;
        let Way::Stretch(left) = p.way else {
            return None;
        };
        let k = factor(&p.base, p.at, left, p.by).ok()?;
        let (_, sound) = kinds_of(&p.base, &p.clips);
        let later = sound.iter().map(|&(i, j)| {
            let c = &p.base.tracks[i].lane.clips[j];
            let len = k.of(c.len);
            match left {
                true => (i, c.end().saturating_sub(len), c.end()),
                false => (i, c.start, c.start + len),
            }
        });
        let c = &p.base.tracks[p.at.0].lane.clips[p.at.1];
        let edge = if left { c.start } else { c.end() };
        Some(Stretching {
            label: k.label(),
            edge: (p.at.0, edge.saturating_add_signed(p.by)),
            later: later.collect(),
        })
    }
}

#[cfg(test)]
#[path = "edge_tests.rs"]
mod tests;
