// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    bridge::Tool,
    session::{elastic::Edit, level::Fade, Clip as Audio},
};
/// Shortest fade a drag or a step leaves. Below it there is none.
const BRIEF: u64 = 48;

/// Set a fade in or out to a number of frames.
pub(super) fn set_fade(c: &mut Audio, rising: bool, frames: u64) {
    let frames = frames.min(c.len);
    let end = c.offset + c.len;
    let new = (frames >= BRIEF).then(|| {
        if rising {
            (c.offset, c.offset + frames)
        } else {
            (end - frames, end)
        }
    });
    if rising {
        c.fade_in = new;
    } else {
        c.fade_out = new;
    }
}
/// Frames of the clip its fade covers.
pub(super) fn fade_len(c: &Audio, rising: bool) -> u64 {
    let end = c.offset + c.len;
    if rising {
        c.fade_in.map_or(0, |f| f.1.clamp(c.offset, end) - c.offset)
    } else {
        c.fade_out.map_or(0, |f| end - f.0.clamp(c.offset, end))
    }
}

impl Studio {
    /// The clip with one fade changed by a drag of `dt` frames. Its handle never
    /// comes closer to the edge than `least`, which stands for no fade.
    pub(super) fn dragged_fade(&self, c: &Audio, rising: bool, dt: f64, least: f64) -> Audio {
        let mut out = c.clone();
        let now = (fade_len(c, rising) as f64).max(least);
        let len = now + if rising { dt } else { -dt };
        set_fade(&mut out, rising, if len > least { len as u64 } else { 0 });
        out
    }
    /// Give a fade the next shape.
    pub(super) fn fade_shape(&mut self, i: usize, j: usize, rising: bool) -> Result<()> {
        let mut shape = Fade::Linear;
        self.change_inner(|r| {
            let t = r.session.tracks.get_mut(i).context("Select a track")?;
            let c = t.lane.clips.get_mut(j).context("Select a clip")?;
            let slot = if rising {
                &mut c.level.shape.0
            } else {
                &mut c.level.shape.1
            };
            *slot = slot.step(1);
            shape = *slot;
            (r.track, r.clip) = (i, j);
            Ok(())
        })?;
        let side = if rising { "in" } else { "out" };
        self.status = said!("Fade {side}: {shape}   •   Ctrl+Z to undo", side, shape = shape.name());
        Ok(())
    }
    /// A failed operation cannot leave a half-edited arrangement in memory.
    pub(super) fn change_inner(
        &mut self,
        edit: impl FnOnce(&mut Revision) -> Result<()>,
    ) -> Result<()> {
        ensure!(!self.recording(), "Stop recording first");
        // Tempo steps add up while the audio that follows them is on its way.
        let mut draft = match self.wave.pending_tempo(self.now.id) {
            Some(r) => r,
            None => self.now.clone(),
        };
        draft.session.use_phrases_everywhere()?;
        edit(&mut draft)?;
        let stale = draft.session.stale_frames();
        if stale > 0 || !draft.session.time_same(&self.now.session) {
            // A few bars of notes are there at once. More would hold the window.
            if draft.session.followers() > 0 || stale > RATE as u64 * 20 {
                return self.wave_refit(draft);
            }
            draft.session.refit_audio()?;
        } else {
            draft.session.conform()?;
        }
        draft.track = draft
            .track
            .min(draft.session.tracks.len().saturating_sub(1));
        draft.clip = draft
            .session
            .tracks
            .get(draft.track)
            .map_or(0, |t| draft.clip.min(t.lane.clips.len().saturating_sub(1)));
        let base = std::mem::replace(&mut self.now, draft);
        self.commit(base);
        self.rebuild()?;
        self.status = say("Updated • Ctrl+Z to undo").into();
        Ok(())
    }
    pub(super) fn change(
        &mut self,
        edit: impl FnOnce(&mut Session, usize, usize) -> Result<()>,
    ) -> Result<()> {
        self.change_inner(|r| edit(&mut r.session, r.track, r.clip))
    }
    pub(super) fn stems(&mut self) -> Result<()> {
        self.mastering_start(mastering::Work::Stems)
    }
    /// Why no files of stem types can be written now.
    pub(super) fn types_refusal(&self) -> Option<&'static str> {
        if self.busy() || self.mastering_busy() {
            return Some(commands::BUSY);
        }
        let none = (self.now.session.end() == 0).then_some("There is nothing to export yet");
        none.or_else(|| self.mastering_range_refusal())
    }
    pub(super) fn export_types(&mut self) -> Result<()> {
        self.mastering_start(mastering::Work::Types)
    }
    pub(super) fn clip_tools(&self) -> Vec<Tool> {
        let Some(t) = self.now.session.tracks.get(self.now.track) else {
            return vec![];
        };
        let l = &t.lane;
        let c = &l.clips[self.now.clip];
        let ms = |rising| match fade_len(c, rising) {
            0 => say("Off").into(),
            n => told!("{what} ms", what = (n as f64 * 1000. / RATE as f64).round()),
        };
        let reversed = c.stretch().is_some_and(|w| w.reversed());
        vec![
            tool("Edit", "Split all", "At cursor", false),
            tool("Edit", "Duplicate", keymap::with_ctrl('D'), false),
            tool("Edit", "Slip source", "±10ms", false),
            tool(
                "Edit",
                "Silence",
                if c.silent { "On" } else { "Off" },
                c.silent,
            ),
            tool("Blend", "Fade in", ms(true), c.fade_in.is_some()),
            tool("Blend", "Fade out", ms(false), c.fade_out.is_some()),
            tool("Blend", "Crossfade", "Overlap", false),
            tool("Blend", "Clear fades", "Reset", false),
            tool("Takes", "Comp group", l.comp_group, l.comp_group > 0),
            tool("Takes", "Comp region", "Apply", false),
            tool("Takes", "Stretch", "±10%", false),
            tool(
                "Takes",
                "Fit to bar",
                self.now.session.section(c.start).signature(),
                false,
            ),
            tool("Track", "Move earlier", "1 beat", false),
            tool("Track", "Move later", "1 beat", false),
            tool("Track", "Remove track", "Undoable", false),
            tool("Track", "Print stems", "Render", false),
            tool(
                "Shape",
                "Fade in curve",
                c.level.shape.0.name(),
                c.level.shape.0 != Fade::Linear,
            ),
            tool(
                "Shape",
                "Fade out curve",
                c.level.shape.1.name(),
                c.level.shape.1 != Fade::Linear,
            ),
            tool(
                "Shape",
                "Gain",
                clip::decibels(c.level.gain),
                c.level.gain != 1.,
            ),
            tool(
                "Shape",
                "Pan",
                clip::pan_name(c.level.pan),
                c.level.pan != 0.,
            ),
            tool("Print", "Normalize", "Peak / LUFS", false),
            tool(
                "Print",
                "Reverse",
                if reversed { "On" } else { "Off" },
                reversed,
            ),
            tool(
                "Print",
                "Select next clip",
                "+1",
                self.wave.extent.is_some(),
            ),
            tool("Print", "Consolidate", "To one clip", false),
        ]
        .into_iter()
        .chain(self.bounce_rows())
        .collect()
    }
    pub(super) fn clip_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            1 => return self.action(Duplicate),
            10 | 11 => return self.fit_length(k == 11, d),
            15 => return self.stems(),
            20 => return self.wave_normalize(d < 0),
            21 => {
                return self.wave_warp(Edit::Reverse, "Reversing", "Reversed   •   Ctrl+Z to undo")
            }
            22 => return self.wave_extend_next(),
            23 => return self.wave_consolidate(),
            24..=28 => return self.bounce_row(k - 24),
            _ => {}
        }
        let at = self.cursor;
        self.change(|s, i, j| {
            s.tracks
                .get(i)
                .and_then(|t| t.lane.clips.get(j))
                .context("Select a clip")?;
            let map = s.sections();
            let t = s.tracks.get_mut(i).context("Select a track")?;
            let available = t.room(&t.lane.clips[j]);
            let c = &mut t.lane.clips[j];
            let (lo, hi) = c.elastic_bounds().unwrap_or((0, available));
            let len = c.len;
            let before = matches!(k, 2 | 4 | 5 | 7 | 18 | 19).then(|| c.clone());
            match k {
                0 => s.edit(i, j, "Group split", at)?,
                2 => {
                    c.offset = (c.offset as i64 + d as i64 * 480)
                        .clamp(lo as i64, (hi.saturating_sub(len)) as i64)
                        as u64
                }
                3 => c.silent = !c.silent,
                4 | 5 => {
                    let rising = k == 4;
                    // From nothing to 50 ms, then in steps of 10 ms.
                    let now = fade_len(c, rising) as i64;
                    let next = if now == 0 && d > 0 {
                        2400
                    } else {
                        now + d as i64 * 480
                    };
                    set_fade(c, rising, next.max(0) as u64);
                }
                6 => s.edit(i, j, "Crossfade", 0)?,
                7 => {
                    c.fade_in = None;
                    c.fade_out = None;
                }
                8 => t.lane.comp_group = (t.lane.comp_group as i32 + d).rem_euclid(17) as u8,
                9 => s.edit(i, j, "Comp", 0)?,
                12 | 13 => {
                    for part in &mut t.lane.clips {
                        let by = if k == 12 { -1. } else { 1. };
                        let to = tempo::beat(&map, part.start as f64) + by;
                        ensure!(to >= -1e-6, "Already at start");
                        let to = tempo::frame(&map, to);
                        ensure!(to + part.len <= MAX_FRAMES, "Timeline limit");
                        part.start = to;
                    }
                }
                14 => {
                    s.tracks.remove(i);
                }
                16 => c.level.shape.0 = c.level.shape.0.step(d),
                17 => c.level.shape.1 = c.level.shape.1.step(d),
                18 => {
                    let db = 20. * c.level.gain.max(1e-4).xlog10() + d as f32;
                    c.level.gain = if db < -72. {
                        0.
                    } else {
                        10f32.xpowf(db / 20.).min(session::level::MAX_GAIN)
                    };
                }
                19 => {
                    let pan = (c.level.pan * 100.).round() + d as f32 * 5.;
                    c.level.pan = (pan / 100.).clamp(-1., 1.);
                }
                _ => bail!("Unknown clip operation"),
            }
            // What is at its end already leaves no step to undo.
            if before.is_some_and(|c| s.tracks[i].lane.clips[j] == c) {
                bail!(match k {
                    2 if hi.saturating_sub(len) <= lo => "This clip shows all of its audio. Trim it first",
                    2 => "There is no more audio on that side",
                    4 | 5 => "This fade cannot change any further",
                    7 => "This clip has no fades",
                    _ => "It is at its end already",
                });
            }
            Ok(())
        })
    }
    /// Stretch to a bar, or by a tenth.
    fn fit_length(&mut self, bar: bool, d: i32) -> Result<()> {
        let s = &self.now.session;
        let c = s
            .tracks
            .get(self.now.track)
            .and_then(|t| t.lane.clips.get(self.now.clip))
            .context("Select a clip")?;
        let section = s.section(c.start);
        let frames = if bar {
            s.stretch_of(c.start, section.measure()).round() as u64
        } else if d > 0 {
            c.len * 11 / 10
        } else {
            c.len * 9 / 10
        };
        self.wave_warp(
            Edit::Length(frames),
            "Stretching",
            "Clip stretched   •   Ctrl+Z to undo",
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edit_history_and_meter() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.action(Tab(Tab::Tools(2)))?;
        a.refresh_tools(740.);
        a.action(Tool(4))?;
        assert!(a.now.session.tracks[0].lane.clips[0].fade_in.is_some());
        let id = a.now.id;
        assert!(a.action(Tool(12)).is_err());
        assert_eq!(a.now.id, id);
        a.action(Tool(14))?;
        assert_eq!(a.now.session.tracks.len(), 5);
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks.len(), 6);
        a.change(|s, _, _| {
            s.meter = 7;
            Ok(())
        })?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("meter.tcs");
        a.now.session.save(&path, false)?;
        assert_eq!(Session::open(&path)?.meter, 7);
        Ok(())
    }
}
/// A tool that has nothing to do says why and leaves no step to undo.
#[cfg(test)]
#[test]
fn clip_tools_at_their_end_say_so() -> Result<()> {
    let hum = session::create("Hum".into(), |w| {
        (0..RATE).try_for_each(|i| Ok(w.write_sample((i as f32 * 0.01).sin() * 0.1)?))
    })?;
    let s = Session { tracks: vec![hum], ..Session::default() };
    let mut a = Studio::from_session(s, "Hum".into());
    let refused = |a: &mut Studio, k: usize, d: i32, why: &str| -> Result<()> {
        let (n, id) = (a.undo.len(), a.now.id);
        let e = a.clip_tool(k, d).err().context("it was done")?.to_string();
        assert!(e.contains(why), "{k} {d}: {e}");
        assert_eq!((a.undo.len(), a.now.id), (n, id));
        Ok(())
    };
    for d in [1, -1] {
        refused(&mut a, 2, d, "shows all of its audio")?;
    }
    refused(&mut a, 4, -1, "cannot change")?;
    refused(&mut a, 7, 1, "no fades")?;
    a.change(|s, _, _| {
        s.tracks[0].lane.clips[0].len -= 960;
        Ok(())
    })?;
    let at = |a: &Studio| a.now.session.tracks[0].lane.clips[0].offset;
    for want in [480, 960] {
        a.clip_tool(2, 1)?;
        assert_eq!(at(&a), want);
    }
    refused(&mut a, 2, 1, "on that side")?;
    a.clip_tool(2, -1)?;
    assert_eq!(at(&a), 480);
    for _ in 0..20 {
        a.clip_tool(19, 1)?;
    }
    refused(&mut a, 19, 1, "at its end")
}
#[cfg(test)]
#[test]
fn warp_preserves_outer_bounds_and_original_media() -> Result<()> {
    let mut s = Studio::new(None)?.now.session;
    let src = s.tracks[0].clone();
    let end = src.lane.clips[0].end();
    ensure!(
        s.warp(0, 0, end / 2, end * 2).is_err(),
        "Invalid anchor accepted"
    );
    assert_eq!(s.tracks[0].lane.clips, src.lane.clips);
    s.warp(0, 0, end / 2, end / 2 + 480)?;
    assert_eq!(s.tracks[0].lane.clips[1].start, end / 2 + 480);
    assert_eq!(s.tracks[0].lane.clips[1].end(), end);
    // The clip is audio now. That of its notes stays beside it as it was.
    let c = &s.tracks[0].lane.clips[0];
    assert!(c.audio && s.tracks[0].media_of(c).frames >= src.media.frames);
    let kept = s.tracks[0].media.samples(0, src.media.frames)?;
    assert_eq!(kept, src.media.samples(0, src.media.frames)?);
    Ok(())
}
