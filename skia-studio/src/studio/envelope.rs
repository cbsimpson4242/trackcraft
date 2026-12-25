// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
#[derive(Default)]
pub(super) struct Editor {
    pub mode: usize,
    pub pan: bool,
    current: Option<f32>,
    last: Option<u64>,
    original: Option<Vec<(u64, f32)>>,
    base: Option<u64>,
    moving: Option<u64>,
}
fn points(l: &mut session::Lane, pan: bool) -> &mut Vec<(u64, f32)> {
    if pan {
        &mut l.pan_curve
    } else {
        &mut l.automation
    }
}
fn set(pts: &mut Vec<(u64, f32)>, at: u64, value: f32) {
    match pts.binary_search_by_key(&at, |x| x.0) {
        Ok(i) => pts[i].1 = value,
        Err(i) => pts.insert(i, (at, value)),
    }
}
fn near(
    h: Hit,
    pts: &[(u64, f32)],
    pan: bool,
    start: u64,
    span: u64,
    x: f32,
    y: f32,
) -> Option<u64> {
    pts.iter()
        .filter_map(|&(at, v)| {
            let dx = h.x + h.w * ((at as f64 - start as f64) / span.max(1) as f64) as f32 - x;
            let dy = h.y + h.h * (1. - (v + if pan { 1. } else { 0. }) * 0.5) - y;
            let d = dx * dx + dy * dy;
            (d <= 100.).then_some((d, at))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}
impl Studio {
    fn update_curve(&self) {
        if let Some(play) = &self.play {
            let i = self.now.track;
            use audio::automation::{Owner, Param};
            for p in [Param::Gain, Param::Pan] {
                play.curve(&self.now.session, Owner::Track(i), &p);
            }
        }
    }
    pub(super) fn curve_press(&mut self, h: Hit, x: f32, y: f32, remove: bool) -> Result<()> {
        ensure!(
            !self.live.running && !self.recording() && !self.midi_recording(),
            "Finish recording or launching before editing"
        );
        let pan = self.envelope.pan;
        let track = self
            .now
            .session
            .tracks
            .get_mut(self.now.track)
            .context("Select a track")?;
        let found = near(
            h,
            points(&mut track.lane, pan),
            pan,
            self.start,
            self.span,
            x,
            y,
        );
        if remove {
            let at = found.context("Right click a point to remove it")?;
            return self.change(|s, i, _| {
                points(&mut s.tracks[i].lane, pan).retain(|p| p.0 != at);
                Ok(())
            });
        }
        self.envelope.moving = found;
        self.drag = Some(Drag {
            hit: h,
            x,
            y,
            base: self.now.clone(),
            changed: false,
        });
        if found.is_none() || self.writing() {
            self.curve_motion(x, y);
        }
        Ok(())
    }
    pub(super) fn envelope_writing(&self) -> bool {
        self.envelope.base.is_some()
    }
    fn writing(&self) -> bool {
        self.envelope.mode > 0
            && self.play.is_some()
            && self.tab == Tab::Tools(10)
            && self.drag.as_ref().is_none_or(|d| d.hit.action == Curve)
            && !self.live.running
            && !self.recording()
            && !self.midi_recording()
    }
    pub(super) fn curve_motion(&mut self, x: f32, y: f32) {
        let Some(d) = &self.drag else { return };
        let h = d.hit;
        let pan = self.envelope.pan;
        let value = 2. * (1. - ((y - h.y) / h.h.max(1.)).clamp(0., 1.)) - if pan { 1. } else { 0. };
        if self.writing() {
            self.envelope.current = Some(value);
            self.write_tick();
            return;
        }
        let at = self
            .grid(
                self.start as f64
                    + self.span as f64 * ((x - h.x) / h.w.max(1.)).clamp(0., 1.) as f64,
            )
            .min(self.now.session.end());
        let i = self.now.track;
        let Some(t) = self.now.session.tracks.get_mut(i) else {
            return;
        };
        let pts = points(&mut t.lane, pan);
        let old = &d.base.session.tracks[i].lane;
        pts.clone_from(if pan { &old.pan_curve } else { &old.automation });
        pts.retain(|p| Some(p.0) != self.envelope.moving);
        set(pts, at, value);
        self.drag.as_mut().unwrap().changed = true;
        self.update_curve();
    }
    pub(super) fn write_tick(&mut self) {
        if !self.writing() {
            return;
        }
        let mode = self.envelope.mode;
        if mode != 3 && self.envelope.current.is_none() {
            return;
        }
        let at = self.play.as_ref().unwrap().position();
        self.write_point(at);
    }
    fn write_point(&mut self, at: u64) {
        let i = self.now.track;
        if i >= self.now.session.tracks.len() {
            return;
        }
        let pan = self.envelope.pan;
        if self.envelope.base != Some(self.now.id)
            || self.saved == self.now.id
            || self.busy() && self.envelope.original.is_none()
        {
            let original = points(&mut self.now.session.tracks[i].lane, pan).clone();
            self.commit(self.now.clone());
            self.envelope.original = Some(original);
            self.envelope.base = Some(self.now.id);
            self.envelope.last = None;
        }
        let e = &mut self.envelope;
        let l = &mut self.now.session.tracks[i].lane;
        let stepped = l.stepped;
        let pts = points(l, pan);
        let original = e.original.as_ref().unwrap();
        let eval = |t| {
            if pan && original.is_empty() {
                0.
            } else {
                audio::curve_value(original, t, stepped)
            }
        };
        let value = *e.current.get_or_insert_with(|| eval(at));
        if let Some(prev) = e.last.filter(|&prev| prev < at) {
            let from = pts.partition_point(|x| x.0 <= prev);
            let to = pts.partition_point(|x| x.0 < at);
            pts.drain(from..to);
            if from >= 2 && pts[from - 1].1 == value && pts[from - 2].1 == value {
                pts.remove(from - 1);
            }
        } else if at > 0 && e.last != Some(at) {
            set(pts, at - 1, eval(at - 1));
        }
        set(pts, at, value);
        if at < MAX_FRAMES {
            set(pts, at + 1, eval(at + 1));
        }
        e.last = Some(at);
        self.update_curve();
    }
    pub(super) fn finish_write(&mut self) {
        self.envelope.current = None;
        self.envelope.last = None;
        self.envelope.original = None;
        self.envelope.base = None;
    }
    pub(super) fn edit_curve(&mut self, a: Action) -> Result<()> {
        self.finish_write();
        let pan = self.envelope.pan;
        match a {
            AutoPan => self.envelope.pan = !pan,
            WriteMode => {
                self.envelope.mode = (self.envelope.mode + 1) % 4;
                self.status = [
                    "Read and edit",
                    "Touch • hold and drag during playback",
                    "Latch • drag to begin, stop to finish",
                    "Write • overwrites from playback start",
                ][self.envelope.mode]
                    .into();
            }
            AutoClear => self.change(|s, i, _| {
                points(&mut s.tracks[i].lane, pan).clear();
                Ok(())
            })?,
            AutoShape => self.change(|s, i, _| {
                let l = &mut s.tracks[i].lane;
                l.stepped = !l.stepped;
                Ok(())
            })?,
            _ => {}
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selecting_a_clip_on_another_track_disarms_live_writing() -> Result<()> {
        let mut a = Studio::new(None)?;
        let other = a.now.session.tracks[1].lane.automation.clone();
        a.envelope.mode = 2;
        a.envelope.current = Some(0.2);
        a.write_point(0);
        a.hits = vec![Hit {
            action: Clip(1, 0),
            x: 0.,
            y: 0.,
            w: 10.,
            h: 10.,
        }];
        a.press(5., 5.)?;
        assert!(!a.envelope_writing());
        assert_eq!(a.envelope.mode, 0);
        assert_eq!(a.now.session.tracks[1].lane.automation, other);
        Ok(())
    }
    #[test]
    fn edit_move_delete_undo() -> Result<()> {
        let mut a = Studio::new(None)?;
        let h = Hit {
            action: Curve,
            x: 0.,
            y: 0.,
            w: 800.,
            h: 200.,
        };
        a.hits = vec![h];
        a.press(200., 50.)?;
        a.release()?;
        assert_eq!(a.now.session.tracks[0].lane.automation, [(a.span / 4, 1.5)]);
        a.press(200., 50.)?;
        a.motion(400., 100.);
        a.release()?;
        assert_eq!(a.now.session.tracks[0].lane.automation, [(a.span / 2, 1.)]);
        a.adjust_at(400., 100., -1)?;
        assert!(a.now.session.tracks[0].lane.automation.is_empty());
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[0].lane.automation.len(), 1);
        Ok(())
    }
    #[test]
    fn live_write_preserves_surrounding_curve_and_single_undo() -> Result<()> {
        let mut a = Studio::new(None)?;
        let original = vec![(0, 0.), (200, 2.)];
        a.now.session.tracks[0].lane.automation = original.clone();
        a.envelope.current = Some(0.25);
        for at in 50..120 {
            a.write_point(at);
        }
        let pts = &a.now.session.tracks[0].lane.automation;
        assert_eq!(audio::curve_value(pts, 100, false), 0.25);
        assert_eq!(audio::curve_value(pts, 120, false), 1.2);
        assert!(pts.len() <= 6);
        a.finish_write();
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[0].lane.automation, original);
        Ok(())
    }
}
