// SPDX-License-Identifier: GPL-3.0-or-later
//! Sections of whole tempo that begin at any frame, as projects had them before
//! the tempo map. They are still read, played and saved as they were.
use super::{
    tempo::{Bpm, Meter, Point},
    *,
};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Marker {
    pub frame: u64,
    pub bpm: Bpm,
    pub meter: u8,
}
pub(super) fn valid(map: &[Marker]) -> bool {
    map.len() <= 512
        && map.windows(2).all(|w| w[0].frame < w[1].frame)
        && map.iter().all(|m| {
            (1..MAX_FRAMES).contains(&m.frame)
                && m.bpm.valid()
                && (1..=32).contains(&m.meter)
        })
}
impl Session {
    pub(super) fn classic_sections(&self) -> Vec<Section> {
        let mut out = Vec::with_capacity(self.markers.len() + 1);
        let mut prev = Section {
            bpm: self.bpm,
            to: self.bpm,
            meter: self.meter,
            ..Section::default()
        };
        for m in &self.markers {
            prev.end = m.frame;
            let whole = RATE as u128 * 60 * 1_000_000 * prev.meter as u128;
            let speed = prev.bpm.micros() as u128;
            let ticks = (m.frame - prev.frame) as u128 * speed;
            // A partial bar closes at the marker. Allow half a sample of rounding.
            let bars = ticks.saturating_sub(speed / 2).div_ceil(whole).max(1);
            prev.span = (m.frame - prev.frame) as f64 * prev.bpm.f64() / (RATE as f64 * 60.);
            out.push(prev);
            prev = Section {
                beats: prev.beats + prev.span,
                frame: m.frame,
                end: MAX_FRAMES + 1,
                bpm: m.bpm,
                to: m.bpm,
                meter: m.meter,
                bar: prev.bar + bars as u64,
                exact: m.frame as f64,
                span: f64::INFINITY,
                ..prev
            };
        }
        out.push(prev);
        out
    }
    /// Another tempo and meter from a frame on. What the timeline holds stays
    /// at its frames. `Session::retimed` moves it along.
    pub fn timing(&mut self, m: Marker) -> Result<()> {
        ensure!(
            m.bpm.valid() && (1..=32).contains(&m.meter) && m.frame < MAX_FRAMES,
            "Invalid section"
        );
        if !self.tempo.is_default() {
            let map = self.sections();
            let at = tempo::parts(tempo::snapped(&map, m.frame as i64));
            let (mut points, mut meters) = (self.points(), self.meters());
            points.retain(|p| p.at != at);
            points.push(Point {
                at,
                bpm: m.bpm,
                ramp: false,
            });
            meters.retain(|q| q.at != at);
            meters.push(Meter {
                at,
                over: m.meter,
                under: tempo::at(&map, m.frame).under,
            });
            return self.set_tempo_map(&points, &meters);
        }
        if m.frame == 0 {
            self.bpm = m.bpm;
            self.meter = m.meter;
            return Ok(());
        }
        match self.markers.binary_search_by_key(&m.frame, |p| p.frame) {
            Ok(i) => self.markers[i] = m,
            Err(i) => {
                ensure!(self.markers.len() < 512, "Section limit reached");
                self.markers.insert(i, m)
            }
        }
        Ok(())
    }
}
