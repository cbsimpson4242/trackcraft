// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Marker {
    pub frame: u64,
    pub bpm: u32,
    pub meter: u8,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub beats: f64,
    pub frame: u64,
    pub end: u64,
    pub bpm: u32,
    pub meter: u8,
    pub bar: u64,
}
pub(super) fn valid(map: &[Marker]) -> bool {
    map.len() <= 512
        && map.windows(2).all(|w| w[0].frame < w[1].frame)
        && map.iter().all(|m| {
            (1..MAX_FRAMES).contains(&m.frame)
                && (30..=300).contains(&m.bpm)
                && (1..=16).contains(&m.meter)
        })
}
impl Session {
    pub fn sections(&self) -> Vec<Section> {
        let mut out = Vec::with_capacity(self.markers.len() + 1);
        let mut prev = Section {
            beats: 0.,
            frame: 0,
            end: MAX_FRAMES + 1,
            bpm: self.bpm,
            meter: self.meter,
            bar: 1,
        };
        for m in &self.markers {
            prev.end = m.frame;
            out.push(prev);
            let whole = RATE as u64 * 60 * prev.meter as u64;
            let ticks = (m.frame - prev.frame) * prev.bpm as u64;
            // A partial bar closes at the marker. Allow half a sample of rounding.
            let bars = ticks
                .saturating_sub(prev.bpm as u64 / 2)
                .div_ceil(whole)
                .max(1);
            prev = Section {
                beats: prev.beats + ticks as f64 / (RATE as f64 * 60.),
                frame: m.frame,
                end: MAX_FRAMES + 1,
                bpm: m.bpm,
                meter: m.meter,
                bar: prev.bar + bars,
            };
        }
        out.push(prev);
        out
    }
    pub fn section(&self, frame: u64) -> Section {
        let sections = self.sections();
        sections[sections.partition_point(|s| s.frame <= frame) - 1]
    }
    pub fn timing(&mut self, m: Marker) -> Result<()> {
        ensure!(
            (30..=300).contains(&m.bpm) && (1..=16).contains(&m.meter) && m.frame < MAX_FRAMES,
            "Invalid section"
        );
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
