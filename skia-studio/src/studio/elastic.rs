// SPDX-License-Identifier: GPL-3.0-or-later
//! Warp marker, pitch and tempo controls for the selected clip. The Notes tab
//! has the same edits on a waveform.
use super::{clip::Slices, *};
use crate::bridge::Tool;
use crate::session::{
    elastic::{Edit, Warp, MAX_CENTS},
    stretch::Mode,
};

#[derive(Default)]
pub(super) struct Editor {
    /// Shown in place of the regular clip page.
    pub(super) active: bool,
    marker: usize,
    /// Length to fit, once changed: (track, clip, beats).
    beats: Option<(usize, usize, f64)>,
}

fn seconds(frame: u64) -> String {
    told!("{what:.3}s", what = frame as f64 / RATE as f64)
}
fn trim(x: f64) -> String {
    let s = told!("{x:.2}", x);
    s.trim_end_matches('0').trim_end_matches('.').into()
}

impl Studio {
    /// Clip start, its map, and whether it has been warped.
    fn elastic_clip(&self) -> Result<(u64, Warp, bool)> {
        let c = self
            .now
            .session
            .tracks
            .get(self.now.track)
            .and_then(|t| t.lane.clips.get(self.now.clip))
            .context("Select an audio clip")?;
        if c.reel.is_some() {
            return self.events_map();
        }
        let own = self.now.session.warp_of(c)?;
        let w = self.wave.drafted(c).cloned().unwrap_or(own);
        Ok((c.start, w, c.elastic.is_some()))
    }
    fn elastic_beats(&self, start: u64, w: &Warp) -> f64 {
        match self.elastic.beats {
            Some((t, c, beats)) if (t, c) == (self.now.track, self.now.clip) => beats,
            _ => w.beats().unwrap_or_else(|| {
                let s = &self.now.session;
                s.quarters(start, start + w.len()).round().max(1.)
            }),
        }
    }
    /// Selected marker number and its timeline frame.
    fn elastic_marker(&self, start: u64, w: &Warp) -> Option<(usize, u64)> {
        let i = self.elastic.marker.min(w.markers().len().checked_sub(1)?);
        Some((i, start + w.markers()[i].1))
    }

    pub(super) fn elastic_tools(&self) -> Vec<Tool> {
        let back = tool("Markers", "Back to clip", "‹", true);
        let (start, w, warped) = match self.elastic_clip() {
            Ok(x) => x,
            // Keep the way back and the way out of a clip that lost its audio.
            Err(_) if self.now.session.tracks.is_empty() => return vec![back],
            Err(_) => {
                return vec![
                    back,
                    tool("Markers", "Reset stretch", "Clip outside range", false),
                ]
            }
        };
        let marker = self.elastic_marker(start, &w);
        let place = marker.map_or(say("None").into(), |m| seconds(m.1));
        let beats = self.elastic_beats(start, &w);
        let source = beats * 60. * RATE as f64 / w.source_len() as f64;
        let cents = w.cents();
        let style = w.style();
        let cutting = style.cutting.after;
        let (option, value, on) = match style.mode {
            Mode::Slice => (
                "Fill gaps",
                style.tail.name(),
                style.tail != Default::default(),
            ),
            Mode::Hits => (
                "Fill gaps",
                cutting.name(),
                cutting != Default::default(),
            ),
            _ => (
                "Formants",
                if style.formants { "Held" } else { "Move" },
                style.formants,
            ),
        };
        vec![
            back,
            tool(
                "Markers",
                "Reset stretch",
                if warped { "Original" } else { "Off" },
                false,
            ),
            tool("Markers", "Add marker", "At cursor", false),
            tool("Markers", "Remove marker", "1 / all", false),
            tool(
                "Move",
                "Marker",
                marker.map_or(say("None").into(), |m| {
                    format!("{}/{}", m.0 + 1, w.markers().len())
                }),
                marker.is_some(),
            ),
            tool("Move", "To cursor", &place, false),
            tool("Move", "To nearest beat", &place, false),
            tool("Move", "Nudge", "±5 ms", false),
            tool(
                "Pitch",
                "Semitones",
                told!("{what:+}", what = cents as f64 / 100.),
                cents != 0,
            ),
            tool("Pitch", "Cents", told!("{cents:+}", cents), cents != 0),
            tool("Pitch", "Length", seconds(w.len()), false),
            tool(
                "Pitch",
                "Speed",
                told!("{what:.1}%", what = w.source_len() as f64 * 100. / w.len() as f64),
                w.source_len() != w.len(),
            ),
            tool("Tempo", "Source BPM", trim(source), false),
            tool("Tempo", "Beats", trim(beats), false),
            tool("Tempo", "Half / double", "÷2 ×2", false),
            tool(
                "Tempo",
                "Fit to tempo",
                told!("{bpm_at:.2} BPM", bpm_at = self.now.session.bpm_at(start)),
                w.beats().is_some(),
            ),
            tool(
                "Sound",
                "Mode",
                style.mode.name(),
                style.mode != Mode::Stretch,
            ),
            tool("Sound", option, value, on),
            tool("Sound", "Slice fade", told!("{fade} ms", fade = style.fade), false),
            tool("Sound", "Sensitivity", told!("{sense}%", sense = style.sense), false),
            tool("Onsets", "Follow tempo", "Detect", false),
            tool(
                "Onsets",
                "Quantize",
                told!("{grid_name} {strength}%", grid_name = self.wave.grid_name(), strength = self.wave.strength),
                false,
            ),
            tool("Onsets", "Slice to clips", "Onsets", false),
            tool("Onsets", "Slice to kit", "Onsets", false),
        ]
    }

    pub(super) fn elastic_tool(&mut self, k: usize, d: i32) -> Result<()> {
        if k == 0 {
            self.elastic.active = false;
            return Ok(());
        }
        if k == 1 {
            self.wave_warp(
                Edit::Reset,
                "Resetting",
                "Original audio   •   Ctrl+Z to undo",
            )?;
            self.elastic.beats = None;
            return Ok(());
        }
        let up = d >= 0;
        let (start, w, _) = self.elastic_clip()?;
        let marker = self.elastic_marker(start, &w);
        let selected = || marker.context("Add a warp marker first");
        let style = w.style();
        let edit = match k {
            2 => Edit::Add(self.cursor),
            3 if up => Edit::Remove(selected()?.0),
            3 => {
                selected()?;
                Edit::Clear
            }
            4 => {
                let (i, _) = selected()?;
                let n = w.markers().len();
                let i = (i as i64 + d as i64).rem_euclid(n as i64) as usize;
                self.elastic.marker = i;
                self.status = said!(
                    "Warp marker {number} of {n} • {seconds}",
                    number = i + 1,
                    n,
                    seconds = seconds(start + w.markers()[i].1)
                );
                return Ok(());
            }
            5 => Edit::Move(selected()?.0, self.cursor),
            6 => {
                let (i, at) = selected()?;
                Edit::Move(i, self.now.session.grid_line(at as f64, 1.))
            }
            7 => {
                let (i, at) = selected()?;
                Edit::Move(i, at.saturating_add_signed(d as i64 * 240))
            }
            8 | 9 => {
                let step = if k == 8 { 100 } else { 1 };
                Edit::Pitch(
                    w.cents()
                        .saturating_add(d.saturating_mul(step))
                        .clamp(-MAX_CENTS, MAX_CENTS),
                )
            }
            10 => {
                let end = start + w.len();
                let to = self.now.session.ahead(end, d as f64);
                Edit::Length(to.saturating_sub(start))
            }
            11 => {
                // Whole percent of the original speed.
                let speed = w.source_len() as f64 * 100. / w.len() as f64;
                let next = (speed.round() + d as f64).clamp(25., 400.);
                Edit::Length((w.source_len() as f64 * 100. / next).round() as u64)
            }
            12..=14 => {
                let beats = self.elastic_beats(start, &w);
                let bpm = w.source_len() as f64 / (60. * RATE as f64);
                let beats = match k {
                    12 => ((beats / bpm).round() + d as f64).clamp(20., 400.) * bpm,
                    13 => (beats.round() + d as f64).max(1.),
                    _ => beats * if up { 2. } else { 0.5 },
                }
                .clamp(0.01, 100_000.);
                self.elastic.beats = Some((self.now.track, self.now.clip, beats));
                self.status = said!(
                    "{what} beats at {with} BPM • Fit to tempo applies it",
                    what = trim(beats),
                    with = trim(beats / bpm)
                );
                return Ok(());
            }
            15 => Edit::Fit(self.elastic_beats(start, &w)),
            16 => Edit::Mode(style.mode.step(d)),
            17 => {
                use stretch::Setting::{After, Formants, Gaps};
                let what = stretch::Setting::main(style.mode);
                let what = what.filter(|s| [After, Formants, Gaps].contains(s));
                what.context(stretch::NO_OPTION)?.turned(&w, d)
            }
            18 => Edit::Fade((style.fade as i32 + d * 5).clamp(0, 2000) as u16),
            19 => Edit::Sense((style.sense as i32 + d * 5).clamp(0, 100) as u8),
            20 => Edit::Follow,
            21 if up => Edit::Quantize {
                grid: self.wave.grid_beats(),
                strength: self.wave.strength,
            },
            21 => {
                self.wave.strength = match self.wave.strength {
                    0..=9 => 100,
                    n => n - 10,
                };
                self.status = said!("Quantize strength {strength}%", strength = self.wave.strength);
                return Ok(());
            }
            22 => return self.wave_slice(if up { Slices::Onsets } else { Slices::Grid }),
            23 => return self.wave_kit(if up { Slices::Onsets } else { Slices::Grid }),
            _ => bail!("Unknown stretch control"),
        };
        self.wave_warp(edit.clone(), "Stretching", say("Updated   •   Ctrl+Z to undo"))?;
        match edit {
            Edit::Add(at) => {
                let (start, w, _) = self.elastic_clip()?;
                self.elastic.marker = w
                    .markers()
                    .iter()
                    .position(|m| start + m.1 == at)
                    .unwrap_or(0);
            }
            Edit::Fit(_) => self.elastic.beats = None,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_page_edits_undo_and_reopen() -> Result<()> {
        let mut a = Studio::new(None)?;
        let clip = |a: &Studio| a.now.session.tracks[0].lane.clips[0].clone();
        let original = clip(&a);
        let path = a.now.session.tracks[0].media.path.clone();
        assert_eq!(a.elastic_tools().len(), 24);
        // Six cards of four, which fit the smallest window.
        assert!(a
            .elastic_tools()
            .chunk_by(|p, q| p.group == q.group)
            .all(|g| g.len() == 4));
        assert!(a.elastic_tool(5, 1).is_err() && a.elastic_tool(24, 1).is_err());

        for at in [30000, 60000] {
            a.cursor = original.start + at;
            a.elastic_tool(2, 1)?;
        }
        assert_eq!(a.elastic.marker, 1);
        a.elastic_tool(7, 1)?;
        a.elastic_tool(4, 1)?;
        assert_eq!(a.elastic.marker, 0);
        a.elastic_tool(6, 1)?;
        let markers: Vec<_> = Warp::of(&clip(&a))?.markers().iter().map(|m| m.1).collect();
        assert_eq!(markers, [24000, 60240]);
        a.elastic_tool(8, -1)?;
        a.elastic_tool(9, 1)?;
        assert_eq!(Warp::of(&clip(&a))?.cents(), -99);

        // Four beats at 120 BPM become a 60 BPM source: half its length.
        assert_eq!(a.elastic_beats(original.start, &Warp::of(&clip(&a))?), 4.);
        a.elastic_tool(14, -1)?;
        let id = a.now.id;
        a.elastic_tool(15, 1)?;
        assert_ne!(a.now.id, id);
        assert_eq!(clip(&a).len, original.len / 2);
        assert_eq!(clip(&a).start, original.start);
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("elastic.tcs");
        a.now.session.save(&file, false)?;
        assert_eq!(Session::open(&file)?.tracks[0].lane.clips[0], clip(&a));

        a.action(Undo)?;
        assert_eq!(clip(&a).len, original.len);
        // Every other control changes the sound or says why not.
        for k in 16..24 {
            for d in [1, -1] {
                let _ = a.elastic_tool(k, d);
                assert_eq!(a.elastic_tools().len(), 24);
                while a.now.session.tracks.len() > 6 || clip(&a).len != original.len {
                    a.action(Undo)?;
                }
            }
        }
        a.elastic_tool(1, 1)?;
        // The notes became audio, which is as it was before any of this.
        let plain = session::Clip {
            audio: true,
            offset: clip(&a).offset,
            ..original.clone()
        };
        assert_eq!(clip(&a), plain);
        while !a.undo.is_empty() {
            a.action(Undo)?;
        }
        assert_eq!(clip(&a), original);
        assert_eq!(a.now.session.tracks[0].media.path, path);
        a.elastic.active = true;
        a.elastic_tool(0, 1)?;
        assert!(!a.elastic.active);
        a.now.session.tracks.clear();
        assert_eq!(a.elastic_tools().len(), 1);
        assert!(a.elastic_tool(8, 1).is_err());
        Ok(())
    }
}
