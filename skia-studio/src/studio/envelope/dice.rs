// SPDX-License-Identifier: GPL-3.0-or-later
//! Random ranges of the points on the automation page.
use super::{
    super::dice::{chance, show, step, widened, Turn, NONE, TEMPO},
    *,
};
use crate::audio::automation::dice as thrown;

/// How close to the end of a range the pointer has to be.
const NEAR: f32 = 6.;

impl Studio {
    /// Why ranges cannot be changed here. `wants` some that are there.
    pub(super) fn curve_range_refusal(&self, wants: bool) -> Option<&'static str> {
        if self.on_tempo() {
            return Some(TEMPO);
        }
        let points = self.curve_points();
        let chosen = |p: &&Point| self.envelope.selected.contains(&p.at);
        let some = points.iter().any(|p| chosen(&p));
        if wants {
            let mut all = points.iter().filter(|p| !some || chosen(p));
            return (!all.any(|p| p.dice.some())).then_some(NONE);
        }
        let here = auto::home(&self.now.session, self.curve_owner(), self.curve_cursor());
        let aimed = some || points.iter().any(|p| p.at == here);
        (!aimed).then_some("Select points first")
    }
    pub(in crate::studio) fn curve_range_turn(
        &mut self,
        key: Option<Key>,
        turn: impl Fn(u32) -> Result<Turn>,
    ) -> Result<()> {
        ensure!(!self.on_tempo(), TEMPO);
        let chosen = self.curve_chosen()?;
        let turn = turn(self.curve_scale().map_or(0, |s| s.steps()))?;
        let all = widened(&self.curve_points(), &chosen, turn, chance());
        self.curve_edit(key, all)?;
        self.curve_says();
        Ok(())
    }
    pub(super) fn curve_range_step(&mut self, d: i32) -> Result<()> {
        self.curve_range_turn(Some(Key::Range(d)), |steps| {
            Ok(Turn::By(d as f32 * step(steps)))
        })
    }
    /// New dice for the selected points, or for the whole curve.
    pub(in crate::studio) fn curve_dice(&mut self) -> Result<()> {
        if let Some(why) = self.curve_range_refusal(true) {
            bail!(why);
        }
        let mut all = self.curve_points();
        let chosen = self.envelope.selected.clone();
        let some = all.iter().any(|p| chosen.contains(&p.at));
        thrown::again(&mut all, |p| !some || chosen.contains(&p.at), chance());
        self.curve_edit(None, all)?;
        self.status = say("New dice   •   Ctrl+Z to undo").into();
        Ok(())
    }
    /// What a control of the page says of the selected points.
    pub(super) fn curve_range_shown(&self, points: &[Point]) -> String {
        let chosen = &self.envelope.selected;
        let picked = points.iter().filter(|p| chosen.contains(&p.at));
        let (text, mixed) = inspector::agree(picked.map(Point::spread), |s| show(*s));
        if mixed {
            say("Mixed").into()
        } else {
            text
        }
    }
    /// Whether a press is about a range: by which end, and with Ctrl and Alt by
    /// which point.
    pub(super) fn curve_range_hit(
        &self,
        h: Hit,
        points: &[Point],
        (x, y): (f32, f32),
        found: Option<u64>,
    ) -> Result<Option<(bool, Option<u64>)>> {
        let mods = self.midi.roll.mods;
        if mods.ctrl && mods.alt && !mods.shift {
            ensure!(!self.on_tempo(), TEMPO);
            let at = found.context("Ctrl+Alt+drag a point to give it a random range")?;
            return Ok(Some((true, Some(at))));
        }
        let bare = !mods.ctrl && !mods.alt && !mods.shift && !self.on_tempo();
        let cap = bare.then(|| self.curve_cap(h, points, x, y)).flatten();
        Ok(cap.map(|up| (up, None)))
    }
    /// The end of a range of a selected point there, and whether it is the
    /// upper one.
    pub(super) fn curve_cap(&self, h: Hit, points: &[Point], x: f32, y: f32) -> Option<bool> {
        let (low, high) = self.curve_range();
        let (start, span) = self.curve_view();
        let x = x + (self.envelope.away as f64 / span as f64) as f32 * h.w;
        let up = |v: f32| h.y + h.h * (1. - (v - low) / (high - low));
        let chosen = &self.envelope.selected;
        points
            .iter()
            .filter(|p| p.dice.some() && chosen.contains(&p.at))
            .flat_map(|p| {
                let t = (p.at as f64 - start as f64) / span as f64;
                let dx = (h.x + h.w * t as f32 - x).abs();
                let own = (up(p.value) - y).abs();
                let (a, b) = p.reach();
                [(b, true), (a, false)].map(|(v, top)| (dx, (up(v) - y).abs(), own, top))
            })
            .filter(|(dx, dy, own, _)| dx.max(*dy) <= NEAR && dy < own)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|c| c.3)
    }
}
