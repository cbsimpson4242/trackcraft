// SPDX-License-Identifier: GPL-3.0-or-later
//! The layers and drum pads of the cursor track, as the mixer unfolds them.
use super::{places::Strip, *};
use mixer::Lane;

impl Reach<'_> {
    pub(super) fn layers(&self) -> Vec<Lane> {
        let track = self.c.at(self.a);
        self.a.inner_lanes(track)
    }
    pub(super) fn layer(&self, at: &[Index]) -> Told<Option<Lane>> {
        let n = Self::nth(at, 0)?;
        Ok(self.layers().get(n).copied())
    }
    pub(super) fn read_layer(&mut self, strip: Strip, at: &[Index]) -> Told<Value> {
        let lane = self.layer(at)?;
        let Some((lane, told)) = lane.and_then(|l| Some((l, self.a.inner_told(l)?))) else {
            return Ok(match strip {
                Strip::Exists => false.into(),
                _ => Value::None,
            });
        };
        let (name, mute, solo, active) = told;
        Ok(match strip {
            Strip::Exists => true.into(),
            Strip::Name => name.as_str().into(),
            Strip::Mute => mute.into(),
            Strip::Solo => solo.into(),
            Strip::Active => active.into(),
            Strip::Meter => self.a.inner_peak(lane).into(),
            _ => Value::None,
        })
    }
    pub(super) fn write_layer(&mut self, strip: Strip, at: &[Index], v: &Value) -> Told<()> {
        let lane = self.layer(at)?;
        let Some((lane, told)) = lane.and_then(|l| Some((l, self.a.inner_told(l)?))) else {
            return Ok(());
        };
        let (want, (_, mute, solo, active)) = (v.yes(), told);
        match strip {
            Strip::Mute => self.flip(mute, want, |a| a.inner_mute(lane)),
            Strip::Solo => self.flip(solo, want, |a| a.solo_inside(lane, want && a.solo_ends())),
            Strip::Active => self.flip(active, want, |a| a.inner_rest(lane, !want)),
            _ => {}
        }
        Ok(())
    }
}
