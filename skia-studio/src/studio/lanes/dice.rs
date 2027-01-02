// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of the points in lanes: wider and narrower by keys and by
//! dragging the ends of a range, typed, and thrown with new dice.
use super::{
    super::dice::{chance, show, step, widened, Turn, NONE, TEMPO},
    edit::{Aim, Edits, NO_AIM},
    pointer::How,
    *,
};
use crate::audio::automation::dice as thrown;
use crate::touch::room;

/// Half the width of the end of a range, and how close to it the pointer has
/// to be.
pub const CAP: f32 = 5.;
const NEAR: f32 = 5.;

/// Points of curves by their times.
type Aimed = Vec<(Owner, Param, Vec<u64>)>;

impl Studio {
    /// The selected points, or those in marked time. With `all` a lane without
    /// either has all of its points in it.
    fn dice_aimed(&self, all: bool) -> Aimed {
        let l = &self.arrange.strands;
        let times = |o: Owner, p: &Param, (a, b): (u64, u64)| -> Vec<u64> {
            let points = self.strand_points(o, p);
            let inside = points.iter().filter(|q| a <= q.at && q.at <= b);
            inside.map(|q| q.at).collect()
        };
        let mut out: Aimed = match (self.strand_goal(), &l.at) {
            (Ok(Aim::Time(span, marked)), _) => {
                let marked = marked.into_iter();
                marked.map(|(o, p)| (o, p.clone(), times(o, &p, span))).collect()
            }
            (Ok(Aim::Points(chosen)), _) => {
                let chosen = chosen.into_iter();
                chosen.map(|c| (c.owner, c.param, c.times)).collect()
            }
            (Err(_), Some(p)) if all => {
                let every = times(p.owner, &p.param, (0, u64::MAX));
                vec![(p.owner, p.param.clone(), every)]
            }
            _ => vec![],
        };
        out.retain(|a| !a.2.is_empty());
        out
    }
    /// How far the points that are meant may land from their values.
    pub(in crate::studio) fn strand_spreads(&self) -> Vec<f32> {
        let mut out = vec![];
        for (owner, param, times) in self.dice_aimed(false) {
            let points = self.strand_points(owner, &param);
            let mine = points.iter().filter(|p| times.binary_search(&p.at).is_ok());
            out.extend(mine.map(Point::spread));
        }
        out
    }
    fn strand_diced(&self) -> bool {
        self.dice_aimed(true).iter().any(|(o, p, times)| {
            let points = self.strand_points(*o, p);
            let mut mine = points.iter().filter(|p| times.binary_search(&p.at).is_ok());
            mine.any(|p| p.dice.some())
        })
    }
    /// Why a key for ranges has nothing to do. `wants` ranges that are there.
    pub(super) fn strand_range_refusal(&self, wants: bool) -> Option<&'static str> {
        let all = self.dice_aimed(wants);
        if all.iter().any(|a| a.1 == Param::Tempo) {
            return Some(TEMPO);
        }
        if wants {
            return (!self.strand_diced()).then_some(NONE);
        }
        all.is_empty().then_some(NO_AIM)
    }
    /// Wider or narrower ranges. `turn` goes by the steps of a setting.
    pub(in crate::studio) fn strand_range_turn(
        &mut self,
        key: Option<Key>,
        turn: impl Fn(u32) -> Result<Turn>,
    ) -> Result<()> {
        if let Some(why) = self.strand_range_refusal(false) {
            bail!(why);
        }
        let mut edits: Edits = vec![];
        for (n, (owner, param, times)) in self.dice_aimed(false).into_iter().enumerate() {
            let steps = self.strand_scale(owner, &param).map_or(0, |s| s.steps());
            let points = self.strand_points(owner, &param);
            let out = widened(&points, &times, turn(steps)?, chance() ^ n as u32);
            edits.push((owner, param, out));
        }
        self.strand_apply("Random range", key, edits)?;
        self.strand_range_say();
        Ok(())
    }
    pub(super) fn strand_range_step(&mut self, d: i32) -> Result<()> {
        self.strand_range_turn(Some(Key::Range(d)), |steps| {
            Ok(Turn::By(d as f32 * step(steps)))
        })
    }
    /// Take ranges away from whatever is meant.
    pub(super) fn strand_range_clear(&mut self) -> Result<()> {
        self.strand_reroll("Remove random ranges", |points, times, _| {
            *points = widened(points, times, Turn::Is(0.), 0);
        })?;
        self.status = say("Every point lands on its value   •   Ctrl+Z to undo").into();
        Ok(())
    }
    /// New dice for what is selected, for marked time, or for the whole lane.
    pub(in crate::studio) fn strand_dice(&mut self) -> Result<()> {
        self.strand_reroll("New dice", |points, times, chance| {
            thrown::again(points, |p| times.binary_search(&p.at).is_ok(), chance);
        })?;
        self.status = say("New dice   •   Ctrl+Z to undo").into();
        Ok(())
    }
    fn strand_reroll(
        &mut self,
        label: &str,
        f: impl Fn(&mut Vec<Point>, &[u64], u32),
    ) -> Result<()> {
        if let Some(why) = self.strand_range_refusal(true) {
            bail!(why);
        }
        let mut edits: Edits = vec![];
        for (n, (owner, param, times)) in self.dice_aimed(true).into_iter().enumerate() {
            let mut points = self.strand_points(owner, &param).into_owned();
            f(&mut points, &times, chance() ^ n as u32);
            edits.push((owner, param, points));
        }
        self.strand_apply(label, None, edits)?;
        Ok(())
    }
    /// Where the points that are meant may land.
    pub(super) fn strand_range_say(&mut self) {
        let all = self.strand_spreads();
        let n = all.len();
        if let ([_], Some(text)) = (&all[..], self.strand_range_text()) {
            self.status = text.into();
            return;
        }
        let (text, mixed) = inspector::agree(all.into_iter(), |s| show(*s));
        let text = if mixed { say("Different ranges").into() } else { text };
        self.status = said!("Random range of {what}   •   {text}", what = arrange::count(n, "point"), text);
    }
    /// The same for a single one, by what it may come to.
    fn strand_range_text(&self) -> Option<String> {
        let all = self.dice_aimed(false);
        let (owner, param, times) = all.first()?;
        let points = self.strand_points(*owner, param);
        let i = points.binary_search_by_key(times.first()?, |p| p.at).ok()?;
        let (low, high) = points[i].reach();
        let value = |v| self.strand_value(*owner, param, v);
        Some(match points[i].spread() {
            0. => told!("No random range   •   {value}", value = value(points[i].value)),
            s => told!("Random range {show}   •   {value} to {value2}", show = show(s), value = value(low), value2 = value(high)),
        })
    }

    // --------------------------------------------------------------- pointer

    /// The end of a range of a selected point there: its time, and whether it
    /// is the upper one.
    pub(super) fn strand_cap(&self, n: usize, x: f32, y: f32) -> Option<(u64, bool)> {
        let s = self.arrange.strands.seen.get(n)?;
        if s.folded || self.blocky(&s.place) {
            return None;
        }
        let points = self.strand_points(s.place.owner, &s.place.param);
        let times = self.arrange.strands.times(s.place.owner, &s.place.param);
        let reach = room::reach(NEAR);
        let mut best: Option<(f32, (u64, bool))> = None;
        for p in points.iter().filter(|p| times.binary_search(&p.at).is_ok()) {
            if !p.dice.some() {
                continue;
            }
            let (low, high) = p.reach();
            for (v, up) in [(high, true), (low, false)] {
                let (dx, dy) = (self.strand_x(n, p.at) - x, self.strand_height_of(n, v) - y);
                let far = dx.abs().max(dy.abs());
                // The point itself is closer than an end that lies on it.
                let own = (self.strand_height_of(n, p.value) - y).abs();
                if far <= reach && dy.abs() < own && best.is_none_or(|b| far < b.0) {
                    best = Some((far, (p.at, up)));
                }
            }
        }
        best.map(|b| b.1)
    }
    /// Begin to drag a range: an end of one, or with Ctrl and Alt a point.
    pub(super) fn strand_range_grab(
        &mut self,
        place: &Place,
        found: Option<u64>,
        cap: Option<(u64, bool)>,
    ) -> Result<How> {
        ensure!(place.param != Param::Tempo, TEMPO);
        let (at, up) = match cap {
            Some(c) => c,
            None => (found.context("Ctrl+Alt+drag a point to give it a random range")?, true),
        };
        let l = &mut self.arrange.strands;
        (l.mark, l.fresh) = (None, None);
        l.marked.clear();
        if !l.times(place.owner, &place.param).contains(&at) {
            l.chosen.clear();
            l.put(place.owner, &place.param, vec![at]);
        }
        self.strand_range_say();
        Ok(How::Range(up, chance()))
    }
    /// The curves while a range is dragged by so much.
    pub(super) fn strand_ranged(
        &self,
        was: &Edits,
        chosen: &[Chosen],
        by: f32,
        chance: u32,
    ) -> Edits {
        let mut out = vec![];
        for (n, (w, c)) in was.iter().zip(chosen).enumerate() {
            let steps = self.strand_scale(w.0, &w.1).map_or(0, |s| s.steps());
            let by = match steps {
                0 => by,
                n => (by * n as f32).round() / n as f32,
            };
            if w.1 != Param::Tempo {
                let all = widened(&w.2, &c.times, Turn::By(by), chance ^ n as u32);
                out.push((w.0, w.1.clone(), all));
            }
        }
        out
    }
}
