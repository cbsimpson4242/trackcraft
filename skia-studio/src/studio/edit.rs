// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::bridge::Tool;
impl Studio {
    /// A failed operation cannot leave a half-edited arrangement in memory.
    fn change_inner(&mut self, edit: impl FnOnce(&mut Revision) -> Result<()>) -> Result<()> {
        ensure!(!self.recording(), "Stop recording first");
        let mut draft = self.now.clone();
        edit(&mut draft)?;
        if draft.session.bpm != self.now.session.bpm
            || draft.session.markers != self.now.session.markers
        {
            draft.session.refit_audio()?;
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
        self.status = "Updated • Ctrl+Z to undo".into();
        Ok(())
    }
    pub(super) fn change(
        &mut self,
        edit: impl FnOnce(&mut Session, usize, usize) -> Result<()>,
    ) -> Result<()> {
        self.change_inner(|r| edit(&mut r.session, r.track, r.clip))
    }
    pub(super) fn stems(&mut self) -> Result<()> {
        ensure!(
            !self.busy() && !self.now.session.tracks.is_empty(),
            "Finish file work and choose a session with tracks"
        );
        let p = output_path("stems")?;
        let s = self.now.session.clone();
        self.status = "Rendering aligned stems…".into();
        self.job = Some(std::thread::spawn(move || {
            audio::export(&s, &p)?;
            Ok((p, None))
        }));
        Ok(())
    }
    pub(super) fn clip_tools(&self) -> Vec<Tool> {
        let Some(t) = self.now.session.tracks.get(self.now.track) else {
            return vec![];
        };
        let l = &t.lane;
        let c = &l.clips[self.now.clip];
        vec![
            tool("Edit", "Split all", "At cursor", false),
            tool("Edit", "Duplicate", "Ctrl D", false),
            tool("Edit", "Slip source", "±10ms", false),
            tool(
                "Edit",
                "Silence",
                if c.silent { "On" } else { "Off" },
                c.silent,
            ),
            tool("Blend", "Fade in", "50 ms", c.fade_in.is_some()),
            tool("Blend", "Fade out", "50 ms", c.fade_out.is_some()),
            tool("Blend", "Crossfade", "Overlap", false),
            tool("Blend", "Clear fades", "Reset", false),
            tool("Takes", "Comp group", l.comp_group, l.comp_group > 0),
            tool("Takes", "Comp region", "Apply", false),
            tool("Takes", "Stretch", "±10%", false),
            tool(
                "Takes",
                "Fit to bar",
                format!("{}/4", self.now.session.section(c.start).meter),
                false,
            ),
            tool("Track", "Move earlier", "1 beat", false),
            tool("Track", "Move later", "1 beat", false),
            tool("Track", "Remove track", "Undoable", false),
            tool("Track", "Print stems", "Render", false),
        ]
    }
    pub(super) fn clip_tool(&mut self, k: usize, d: i32) -> Result<()> {
        match k {
            1 => return self.action(Duplicate),
            15 => return self.stems(),
            _ => {}
        }
        let at = self.cursor;
        self.change(|s, i, j| {
            let section = s.section(
                s.tracks
                    .get(i)
                    .and_then(|t| t.lane.clips.get(j))
                    .context("Select a clip")?
                    .start,
            );
            let t = s.tracks.get_mut(i).context("Select a track")?;
            let available = t.source_frames();
            let c = &mut t.lane.clips[j];
            let (lo, hi) = c.elastic_bounds().unwrap_or((0, available));
            let len = c.len;
            let beat = RATE as u64 * 60 / section.bpm as u64;
            match k {
                0 => s.edit(i, j, "Group split", at)?,
                2 => {
                    c.offset = (c.offset as i64 + d as i64 * 480)
                        .clamp(lo as i64, (hi.saturating_sub(len)) as i64)
                        as u64
                }
                3 => c.silent = !c.silent,
                4 | 5 => s.edit(
                    i,
                    j,
                    if k == 4 { "Fade in" } else { "Fade out" },
                    2400.min(len),
                )?,
                6 => s.edit(i, j, "Crossfade", 0)?,
                7 => {
                    c.fade_in = None;
                    c.fade_out = None;
                }
                8 => t.lane.comp_group = (t.lane.comp_group as i32 + d).rem_euclid(17) as u8,
                9 => s.edit(i, j, "Comp", 0)?,
                10 | 11 => {
                    let frames = if k == 11 {
                        beat * section.meter as u64
                    } else if d > 0 {
                        len * 11 / 10
                    } else {
                        len * 9 / 10
                    };
                    s.elastic(i, j, session::elastic::Edit::Length(frames))?;
                }
                12 | 13 => {
                    for part in &mut t.lane.clips {
                        if k == 12 {
                            part.start = part.start.checked_sub(beat).context("Already at start")?
                        } else {
                            ensure!(part.end() + beat <= MAX_FRAMES, "Timeline limit");
                            part.start += beat
                        }
                    }
                }
                14 => {
                    s.tracks.remove(i);
                }
                _ => anyhow::bail!("Unknown clip operation"),
            }
            Ok(())
        })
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
#[cfg(test)]
#[test]
fn warp_preserves_outer_bounds_and_original_media() -> Result<()> {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        return Ok(());
    }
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
    assert_ne!(s.tracks[0].media.path, src.media.path);
    assert!(src.media.path.exists());
    Ok(())
}
