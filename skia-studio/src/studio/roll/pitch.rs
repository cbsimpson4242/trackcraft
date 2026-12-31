// SPDX-License-Identifier: GPL-3.0-or-later
//! The pitch of notes, drawn and changed on the notes themselves. The curves
//! are those of the pitch lane, points are taken along by the same code, and
//! what is left behind is the same: this file only knows other heights.
//!
//! Two tools of the roll work here. The pitch pen adds and moves points, and
//! with Alt draws a glide from one note to a later one. The vibrato pen draws
//! waves along a note, and with Alt a straight line in their place.
use super::super::tools::Tool;
use super::*;
use crate::audio::exact::Exact;
use crate::session::expression::MAX_POINTS;

/// What pitch goes to while it is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grain {
    /// Notes of the project's key. Without one, semitones.
    Key,
    #[default]
    Semitone,
    Half,
    Tenth,
    Cent,
}
impl Grain {
    pub const ALL: [Self; 5] = [
        Self::Key,
        Self::Semitone,
        Self::Half,
        Self::Tenth,
        Self::Cent,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Key => "Notes of the key",
            Self::Semitone => "Semitones",
            Self::Half => "50 cents",
            Self::Tenth => "10 cents",
            Self::Cent => "1 cent",
        }
    }
    /// Cents of one step.
    pub(in crate::studio) fn step(self) -> i32 {
        match self {
            Self::Key | Self::Semitone => 100,
            Self::Half => 50,
            Self::Tenth => 10,
            Self::Cent => 1,
        }
    }
    /// Cents of a fine step.
    pub(super) fn fine(self) -> i32 {
        match self {
            Self::Tenth | Self::Cent => 1,
            _ => 5,
        }
    }
}

/// Settings of the two pens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pen {
    pub grain: Grain,
    /// The last part of a note that glides, in percent of it.
    pub glide: u8,
    /// Waves in ten seconds.
    pub rate: u16,
    /// Cents to either side.
    pub depth: u16,
}
impl Default for Pen {
    fn default() -> Self {
        Self {
            grain: Grain::Semitone,
            glide: 25,
            rate: 55,
            depth: 30,
        }
    }
}

impl Frame {
    /// The height of a pitch in semitones, in the middle of the row of a key.
    pub fn pitch_y(&self, pitch: f32) -> f32 {
        let low = pitch.floor();
        // A key without a row lies between its neighbours.
        let row = |k: i32| {
            let left_out = (0..128).contains(&k) && !self.rows.has(k as u8);
            self.rows.row(k) as f32 - if left_out { 0.5 } else { 0. }
        };
        let (a, b) = (row(low as i32), row(low as i32 + 1));
        let at = a + (b - a) * (pitch - low);
        self.area.y + (self.top as f32 - at - 0.5) * self.row
    }
    /// The pitch at a height.
    pub fn pitch_at(&self, y: f32) -> f32 {
        let (mut low, mut high) = (-128f32, 255f32);
        for _ in 0..24 {
            let middle = (low + high) / 2.;
            match self.pitch_y(middle) > y {
                true => low = middle,
                false => high = middle,
            }
        }
        (low + high) / 2.
    }
}

/// Cents from a key to the nearest note of a scale around so many of them.
fn in_key(k: &ProjectKey, key: u8, cents: f32) -> f32 {
    let at = f32::from(key) + cents / 100.;
    let (below, above) = (at.floor() as i32, at.ceil() as i32);
    let low = (0..12).map(|d| below - d).find(|x| k.has(*x));
    let high = (0..12).map(|d| above + d).find(|x| k.has(*x));
    let near = |x: &i32| ((*x as f32 - at).abs() * 100.).round() as i32;
    let found = low.into_iter().chain(high).min_by_key(near);
    found.map_or(cents, |x| ((x - i32::from(key)) * 100) as f32)
}
/// Cents after so many steps through a scale.
pub(super) fn stepped(k: &ProjectKey, key: u8, cents: i32, by: i32) -> i32 {
    let at = f64::from(key) + f64::from(cents) / 100.;
    let from = if by > 0 { at.floor() } else { at.ceil() } as i32;
    (k.step(from, by) - i32::from(key)) * 100
}
/// Points that go from a time on to another value at the end.
fn glided(old: &[Point], from: u16, to: i16) -> Vec<Point> {
    let mut out: Vec<Point> = old.iter().copied().filter(|p| p.0 < from).collect();
    out.push((from, read(old, from).round() as i16));
    out.push((LIFE, to));
    out
}
/// Waves between two times, around what was there. `waves` are as many as fit
/// between them. Without a depth there is a straight line. Also says whether
/// there was room for all of them.
fn waved(old: &[Point], (a, b): (u16, u16), waves: f64, depth: u16) -> (Vec<Point>, bool) {
    if a >= b {
        return (old.to_vec(), true);
    }
    let first = old.iter().copied().filter(|p| p.0 < a);
    let last = old.iter().copied().filter(|p| p.0 > b);
    let mut out: Vec<Point> = first.collect();
    let last: Vec<Point> = last.collect();
    let end = (b, read(old, b).round() as i16);
    let mut whole = true;
    out.push((a, read(old, a).round() as i16));
    if depth > 0 {
        let room = MAX_POINTS.saturating_sub(out.len() + last.len() + 2) as f64;
        // Eight points draw a round wave, and four its corners.
        let per = if waves * 8. <= room { 8. } else { 4. };
        whole = waves * per <= room;
        let count = (waves * per).min(room).floor() as usize;
        for k in 1..=count {
            let at = k as f64 / (waves * per);
            let t = a + ((b - a) as f64 * at).round() as u16;
            let turn = (k as f64 / per * std::f64::consts::TAU).xsin() as f32;
            let v = read(old, t) + turn * f32::from(depth);
            if t < b {
                out.push((t, Lane::Pitch.fit(v)));
            }
        }
    }
    out.push(end);
    out.extend(last);
    out.dedup_by_key(|p| p.0);
    (out, whole)
}

impl Roll {
    /// Points on the notes have the pointer and the keys, not those of a lane.
    pub(super) fn feel_over(&self) -> bool {
        self.pen_in_hand() && (self.feel.over || self.feel.lane.is_none())
    }
    pub fn pen_in_hand(&self) -> bool {
        matches!(self.tools.tool, Tool::Pitch | Tool::Vibrato)
    }
    /// The lane whose points are at hand.
    pub(in crate::studio) fn feel_lane(&self) -> Option<Lane> {
        match self.feel_over() {
            true => Some(Lane::Pitch),
            false => self.feel.lane,
        }
    }
    /// The curve that the lane below shows of a note.
    pub fn lane_curve(&self, note: usize) -> Vec<Point> {
        match self.feel.lane {
            Some(lane) if self.feel_lane() != Some(lane) => self.kept_curve(note, lane),
            _ => self.feel_curve(note),
        }
    }
    /// Whether a point that the lane below shows is a chosen one.
    pub fn lane_chosen(&self, spot: Spot) -> bool {
        self.feel_lane() == self.feel.lane && self.feel_chosen(spot)
    }
    /// The curve of a note that nothing is changing at the moment.
    pub(super) fn kept_curve(&self, note: usize, lane: Lane) -> Vec<Point> {
        if let Some(points) = self.cast_curve(note, lane) {
            return points;
        }
        let n = self.notes.get(note);
        n.map_or(vec![], |n| n.expression.points(lane))
    }
    /// Notes whose points are drawn on them.
    pub fn pen_notes(&self) -> Vec<usize> {
        if !self.pen_in_hand() {
            return vec![];
        }
        let mut all = self.feel_notes();
        all.retain(|i| !self.is_drum(*i));
        all
    }
    fn is_drum(&self, i: usize) -> bool {
        self.drumming() || is_hit(&self.notes[i])
    }
    /// Where a point lies on its note.
    pub fn pitch_spot(&self, f: &Frame, i: usize, p: Point) -> (f32, f32) {
        let pitch = f32::from(self.notes[i].key) + f32::from(p.1) / 100.;
        (f.x(self.feel_tick(i, p.0)), f.pitch_y(pitch))
    }
    /// Cents of a note at a height.
    fn pitch_cents(&self, f: &Frame, i: usize, y: f32) -> f32 {
        (f.pitch_at(y) - f32::from(self.notes[i].key)) * 100.
    }
    /// The nearest pitch that is wanted, at a time of a note. Without
    /// snapping, and with Shift or Alt, every cent is.
    pub(super) fn pitch_fit(&self, i: usize, t: u16, cents: f32) -> i16 {
        if !self.snap || self.mods.fine() {
            return Lane::Pitch.fit(cents);
        }
        let grain = self.tools.pen.grain;
        let step = grain.step() as f32;
        let whole = (cents / step).round() * step;
        let key = match grain {
            Grain::Key => self.key_at(self.feel_tick(i, t).max(0.) as u32),
            _ => None,
        };
        let n = &self.notes[i];
        Lane::Pitch.fit(key.map_or(whole, |k| in_key(&k, n.key, cents)))
    }

    // ------------------------------------------------------------ pointer

    /// The value under the pointer for a point that is carried.
    pub(super) fn over_value(&self, grid: Area, at: Spot, y: f32) -> i16 {
        let f = self.frame(grid);
        self.pitch_fit(at.0, at.1, self.pitch_cents(&f, at.0, y))
    }
    /// Cents at a height, counted from the lowest key.
    pub(super) fn over_level(&self, grid: Area, y: f32) -> i32 {
        (self.frame(grid).pitch_at(y) * 100.).round() as i32
    }
    fn over_near(&self, f: &Frame, x: f32, y: f32) -> Option<Spot> {
        let mut best: Option<(f32, Spot)> = None;
        for i in self.pen_notes() {
            for p in self.feel_curve(i) {
                let at = self.pitch_spot(f, i, p);
                let far = (at.0 - x).hypot(at.1 - y);
                if far <= NEAR && best.is_none_or(|b| far < b.0) {
                    best = Some((far, (i, p.0)));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// The chosen note that sounds at a time, whose line is nearest to a
    /// height, and how far away that is.
    fn over_line(&self, f: &Frame, x: f32, y: f32) -> Option<(usize, f32)> {
        let tick = f.tick(x);
        let far = |i: usize| {
            let n = &self.notes[i];
            let inside = (n.tick as f64..(n.tick + n.len) as f64).contains(&tick);
            let t = self.feel_time(i, tick);
            let v = read(&self.feel_curve(i), t).round() as i16;
            inside.then(|| (i, (self.pitch_spot(f, i, (t, v)).1 - y).abs()))
        };
        let all = self.pen_notes().into_iter().filter_map(far);
        all.min_by(|a, b| a.1.total_cmp(&b.1))
    }
    /// The note for a pen at a place: one that is chosen, or a new choice.
    fn over_note(&mut self, f: &Frame, x: f32, y: f32) -> Option<(usize, bool)> {
        let line = self.over_line(f, x, y);
        let under = self.touch(f, x, y).map(|h| h.0);
        let under = under.filter(|i| !self.is_drum(*i));
        match (line, under) {
            (Some((i, far)), _) if far <= NEAR => Some((i, true)),
            (_, Some(i)) if self.pen_notes().contains(&i) => Some((i, true)),
            (_, Some(i)) => {
                self.only(i);
                self.cursor = (self.notes[i].tick, self.notes[i].key);
                Some((i, false))
            }
            (line, None) => line.map(|l| (l.0, true)),
        }
    }
    /// A pen came down among the notes.
    pub(in crate::studio::roll) fn over_press(&mut self, grid: Area, x: f32, y: f32) {
        self.feel.drop();
        if !self.feel_over() {
            self.feel.chosen.clear();
        }
        self.feel.over = true;
        let (f, alt) = (self.frame(grid), self.mods.alt);
        let tick = f.tick(x);
        if self.tools.tool == Tool::Vibrato {
            let Some((i, _)) = self.over_note(&f, x, y) else {
                return;
            };
            self.feel.chosen.clear();
            let all = self.pen_notes();
            self.feel_take(if all.contains(&i) { all } else { vec![i] });
            self.feel.hold = Some(Hold::Wave {
                from: tick,
                flat: alt,
            });
            return;
        }
        let cap = self.cap_at((x, y), |i, p| self.pitch_spot(&f, i, p));
        if let Some(up) = cap.filter(|_| !alt && !self.mods.add()) {
            return self.feel_widen(up, self.over_level(grid, y));
        }
        if let Some(spot) = self.over_near(&f, x, y).filter(|_| !alt) {
            return self.feel_grab(spot);
        }
        let Some((i, mine)) = self.over_note(&f, x, y) else {
            let keep = match self.mods.shift {
                true => self.feel.chosen.clone(),
                false => vec![],
            };
            self.feel.hold = Some(Hold::Frame {
                from: (x, y),
                to: (x, y),
                keep,
            });
            return;
        };
        let t = self.feel_time(i, tick);
        if alt {
            self.feel_take([i]);
            self.feel.chosen.clear();
            self.feel.hold = Some(Hold::Glide { note: i, from: t });
            return;
        }
        if !mine {
            // The first click only takes the note to hand.
            return;
        }
        // A new point, which goes on with the pointer.
        let v = self.pitch_fit(i, t, self.pitch_cents(&f, i, y));
        self.feel_take([i]);
        for all in [&mut self.feel.draft, &mut self.feel.before] {
            for d in all.iter_mut().filter(|d| d.note == i) {
                d.points.retain(|p| p.0 != t);
                d.points.push((t, v));
                d.points.sort_by_key(|p| p.0);
            }
        }
        self.feel.chosen = vec![(i, t)];
        self.feel.hold = Some(Hold::Move {
            at: (i, t),
            value: v,
        });
        self.feel_move(0., 0);
    }
    /// A glide or a vibrato follows the pointer.
    pub(super) fn over_motion(&mut self, hold: &Hold, grid: Area, x: f32, y: f32) {
        let f = self.frame(grid);
        match *hold {
            Hold::Glide { note, from } => {
                let to = self.touch(&f, x, y).map(|h| h.0);
                let to = to.filter(|j| self.notes[*j].tick > self.notes[note].tick);
                let old = self.feel.before[0].points.clone();
                self.feel.moved = to.is_some();
                self.feel.draft[0].points = match to {
                    Some(j) => glided(&old, from, self.way_to(note, j)),
                    None => old,
                };
            }
            Hold::Wave { from, flat } => {
                let (a, b) = (from.min(f.tick(x)), from.max(f.tick(x)));
                for k in 0..self.feel.draft.len() {
                    let i = self.feel.draft[k].note;
                    let old = &self.feel.before[k].points;
                    self.feel.draft[k].points = self.wavy(i, old, (a, b), flat).0;
                }
                self.feel.moved = true;
            }
            _ => {}
        }
    }
    /// Cents from one note to where another begins.
    fn way_to(&self, i: usize, j: usize) -> i16 {
        let first = read(&self.notes[j].expression.points(Lane::Pitch), 0);
        let keys = i32::from(self.notes[j].key) - i32::from(self.notes[i].key);
        Lane::Pitch.fit(keys as f32 * 100. + first)
    }
    /// The curve of a note with waves between two ticks.
    fn wavy(&self, i: usize, old: &[Point], (a, b): (f64, f64), flat: bool) -> (Vec<Point>, bool) {
        let n = &self.notes[i];
        let (first, last) = (n.tick as f64, (n.tick + n.len) as f64);
        let (a, b) = (a.max(first), b.min(last));
        if a >= b {
            return (old.to_vec(), true);
        }
        let pen = &self.tools.pen;
        let seconds = (b - a) / PPQ as f64 * 60. / self.bpm.f64();
        let depth = if flat { 0 } else { pen.depth };
        let ends = (self.feel_time(i, a), self.feel_time(i, b));
        waved(old, ends, seconds * f64::from(pen.rate) / 10., depth)
    }
    /// Remove the point under the pointer.
    pub fn over_erase(&mut self, grid: Area, x: f32, y: f32) -> Option<Edit> {
        self.feel.over = true;
        let spot = self.over_near(&self.frame(grid), x, y)?;
        self.feel.chosen = vec![spot];
        self.feel_remove()
    }

    // --------------------------------------------------------------- keys

    /// The note that comes next: the one that begins first after this one has
    /// begun, and of a chord the nearest.
    fn next_note(&self, i: usize) -> Option<usize> {
        let n = &self.notes[i];
        let later = |j: &usize| {
            let m = &self.notes[*j];
            m.tick > n.tick && m.ops.layer == n.ops.layer && !is_hit(m)
        };
        let near = |j: &usize| (self.notes[*j].tick, self.notes[*j].key.abs_diff(n.key));
        (0..self.notes.len()).filter(later).min_by_key(near)
    }
    fn hand_notes(&self) -> Vec<usize> {
        let all = self.feel_notes().into_iter();
        all.filter(|i| !self.is_drum(*i)).collect()
    }
    /// Why notes cannot glide or get a vibrato.
    pub(in crate::studio::roll) fn pen_refusal(&self, glide: bool) -> Option<&'static str> {
        let all = self.hand_notes();
        if all.is_empty() {
            return Some("Select notes first");
        }
        let last = glide && all.iter().all(|i| self.next_note(*i).is_none());
        last.then_some("No note begins after this one")
    }
    /// Let the chosen notes glide to the one that comes next.
    pub(in crate::studio::roll) fn glide(&self) -> Result<Vec<(usize, Note)>> {
        if let Some(why) = self.pen_refusal(true) {
            anyhow::bail!(why);
        }
        let share = f32::from(100 - self.tools.pen.glide.min(100)) / 100.;
        let from = (share * f32::from(LIFE)).round() as u16;
        let one = |i: usize| {
            let j = self.next_note(i)?;
            let mut n = self.notes[i];
            let old = n.expression.points(Lane::Pitch);
            n.expression
                .draw(Lane::Pitch, glided(&old, from, self.way_to(i, j)));
            Some((i, n))
        };
        Ok(self.hand_notes().into_iter().filter_map(one).collect())
    }
    /// Vibrato on the chosen notes, from a chosen point to their end or all
    /// along, or a straight line there. False if there was no room for all of
    /// it.
    pub(in crate::studio::roll) fn vibrato(
        &self,
        flat: bool,
    ) -> Result<(Vec<(usize, Note)>, bool)> {
        if let Some(why) = self.pen_refusal(false) {
            anyhow::bail!(why);
        }
        let mut whole = true;
        let mut one = |i: usize| {
            let mut n = self.notes[i];
            let chosen = self.feel.chosen.iter().filter(|s| s.0 == i).map(|s| s.1);
            let chosen = chosen
                .min()
                .filter(|_| self.feel_lane() == Some(Lane::Pitch));
            let from = self.feel_tick(i, chosen.unwrap_or(0));
            let old = n.expression.points(Lane::Pitch);
            let (new, all) = self.wavy(i, &old, (from, (n.tick + n.len) as f64), flat);
            whole &= all;
            n.expression.draw(Lane::Pitch, new);
            (i, n)
        };
        let all = self.hand_notes().into_iter().map(&mut one).collect();
        Ok((all, whole))
    }
}

#[cfg(test)]
#[path = "pitch_tests.rs"]
mod tests;
