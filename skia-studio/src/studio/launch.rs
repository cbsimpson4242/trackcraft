// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::bridge::Tool;
#[derive(Default)]
pub(super) struct Live {
    pub slot: usize,
    pub pads: bool,
    pub running: bool,
    capture: bool,
    pub(super) heard: Vec<Option<usize>>,
    events: Vec<audio::Launch>,
    overflow: bool,
}
impl Live {
    pub fn listen(&mut self, play: &Playback) {
        for e in play.drain_launches() {
            self.heard.resize(self.heard.len().max(e.track + 1), None);
            self.heard[e.track] = e.slot;
            if self.capture {
                if self.events.len() < 32000 {
                    self.events.push(e)
                } else {
                    self.overflow = true
                }
            }
        }
    }
}
impl Studio {
    pub(super) fn matrix(&mut self, a: Action, clear: bool) -> Result<()> {
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        match a {
            Matrix(i, j) => {
                let t = self.now.session.tracks.get(i).context("Select a track")?;
                ensure!(j < 16, "Invalid scene");
                let filled = t.lane.slot(j).is_some();
                if clear || !filled {
                    ensure!(!self.live.running, "Stop playback to edit slots");
                    ensure!(
                        clear || self.now.track == i,
                        "Select a clip on this track first"
                    );
                    self.change(|s, _, c| s.set_slot(i, j, (!clear).then_some(c)))?;
                } else {
                    if self.now.track != i {
                        self.now.clip = 0;
                    }
                    self.now.track = i;
                    self.live.slot = j;
                    self.launch_tool(4, 1)?;
                }
            }
            Return(i) => {
                ensure!(i < self.now.session.tracks.len(), "Choose a track");
                self.now.track = i;
                self.now.clip = 0;
                self.launch_tool(5, 1)?;
            }
            Scene(j) => {
                ensure!(j < 16, "Choose a scene");
                self.live.slot = j;
                self.launch_tool(6, 1)?;
            }
            Bank(d) => self.launch_tool(0, d)?,
            _ => {}
        }
        Ok(())
    }
    pub fn performing(&self) -> bool {
        self.live.running
    }
    pub(super) fn finish_launch(&mut self) -> Result<()> {
        self.live.running = false;
        self.live.heard.clear();
        let mut events = std::mem::take(&mut self.live.events);
        ensure!(
            !std::mem::take(&mut self.live.overflow),
            "Capture too dense. Arrangement unchanged"
        );
        if events.iter().any(|x| x.slot.is_some()) {
            events.sort_by_key(|x| x.frame);
            let end = self.cursor;
            self.change(|s, _, _| s.capture(&events, end))?;
        }
        Ok(())
    }
    pub(super) fn launch_tools(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let Some(t) = s.tracks.get(self.now.track) else {
            return vec![];
        };
        let a = &self.live;
        let c = t.lane.slot(a.slot);
        let len = c.map_or("Empty".into(), |c| {
            format!(
                "{:.2} beats",
                c.len as f64 * s.bpm as f64 / (60. * RATE as f64)
            )
        });
        let heard = a.heard.get(self.now.track).copied().flatten();
        let mut tools = vec![
            tool("Slot", "Scene", a.slot + 1, false),
            tool("Slot", "Pin clip", self.now.clip + 1, c.is_some()),
            tool("Slot", "Clear slot", "Remove", false),
            tool("Slot", "Length", len, false),
            tool("Perform", "Launch clip", a.slot + 1, heard == Some(a.slot)),
            tool("Perform", "Return track", "Arrange", heard.is_none()),
            tool("Perform", "Launch scene", a.slot + 1, false),
            tool("Perform", "Return all", "Arrange", false),
            tool(
                "Playback",
                "Grid",
                if s.quantum == 0 {
                    "Now".into()
                } else {
                    format!("{} beat(s)", s.quantum)
                },
                false,
            ),
            tool(
                "Playback",
                "Print on stop",
                if a.capture { "Armed" } else { "Off" },
                a.capture,
            ),
            tool(
                "Playback",
                "MIDI pads",
                if self.sync.enabled() {
                    if a.pads {
                        "Pads + clock"
                    } else {
                        "Clock"
                    }
                } else if a.pads {
                    "36–51"
                } else {
                    "Off"
                },
                a.pads,
            ),
            tool(
                "Playback",
                "Follow",
                ["Loop", "Return", "Next"][t.lane.follow as usize],
                t.lane.follow != 0,
            ),
        ];
        for j in a.slot / 4 * 4..a.slot / 4 * 4 + 4 {
            let n = s.tracks.iter().filter(|t| t.lane.slot(j).is_some()).count();
            tools.push(tool(
                "Scenes",
                &format!("Scene {}", j + 1),
                format!("{n} tracks"),
                a.heard.contains(&Some(j)),
            ));
        }
        tools
    }
    pub(super) fn launch_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let j = self.live.slot;
        ensure!(
            !self.live.running || matches!(k,0|4..=7|10|12..=15),
            "Stop playback before changing launch settings"
        );
        match k {
            0 => self.live.slot = (j as i32 + d).rem_euclid(16) as usize,
            1 | 2 => self.change(|s, i, c| s.set_slot(i, j, (k == 1).then_some(c)))?,
            3 => self.change(|s, i, _| {
                let mut clip = s.tracks[i]
                    .lane
                    .slot(j)
                    .context("Pin a clip first")?
                    .clone();
                let max = s.tracks[i].source_frames().saturating_sub(clip.offset);
                ensure!(max > 0, "Check the source range");
                let step = RATE as i64 * 15 / s.bpm as i64;
                clip.len = (clip.len as i64 + step * d as i64)
                    .clamp(step.min(max as i64), max as i64) as u64;
                s.set_slot(i, j, None)?;
                s.tracks[i].lane.slots.as_mut().unwrap()[j] = Some(clip);
                Ok(())
            })?,
            8 => self.change(|s, _, _| {
                let grids = [0, 1, 2, 4];
                let i = grids.iter().position(|&x| x == s.quantum).unwrap_or(1);
                s.quantum = grids[(i as i32 + d).rem_euclid(4) as usize];
                Ok(())
            })?,
            9 => self.live.capture = !self.live.capture,
            10 if d < 0 => self.sync_toggle()?,
            10 => self.live.pads = !self.live.pads,
            11 => self.change(|s, i, _| {
                let lane = &mut s.tracks[i].lane;
                lane.follow = (lane.follow as i32 + d).rem_euclid(3) as u8;
                Ok(())
            })?,
            4..=7 | 12..=15 => {
                if let Some(play) = &self.play {
                    play.cue.silence();
                }
                let track = (k == 4 || k == 5).then_some(self.now.track);
                let slot = match k {
                    5 | 7 => None,
                    12..=15 => Some(j / 4 * 4 + k - 12),
                    _ => Some(j),
                };
                ensure!(
                    self.now
                        .session
                        .tracks
                        .iter()
                        .enumerate()
                        .any(|(i, t)| track.is_none_or(|n| n == i)
                            && slot.is_none_or(|n| t.lane.slot(n).is_some())),
                    "Empty slot or scene"
                );
                if self.looping {
                    self.pause()?;
                    self.looping = false;
                }
                if self.play.is_none() {
                    self.start_playing()?;
                }
                self.play.as_ref().unwrap().launch(track, slot)?;
                self.live.running = true;
                self.status = if self.live.capture {
                    "Capturing • Space prints heard clips to the arrangement"
                } else {
                    "Launch queued • Space ends performance"
                }
                .into();
            }
            _ => {}
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slots_are_independent_and_capture_is_undoable() -> Result<()> {
        let mut app = Studio::new(None)?;
        let before = app.now.session.tracks[0].lane.clips.clone();
        app.launch_tool(1, 1)?;
        app.launch_tool(3, -1)?;
        let lane = &app.now.session.tracks[0].lane;
        assert_eq!(lane.clips, before);
        let len = lane.slot(0).unwrap().len;
        assert!(len < before[0].len);
        app.live.events.push(audio::Launch {
            frame: 0,
            slot: Some(0),
            track: 0,
            ..Default::default()
        });
        app.cursor = len + 12;
        app.finish_launch()?;
        assert_eq!(app.now.session.tracks[0].lane.clips[1].len, 12);
        app.action(Undo)?;
        assert_eq!(app.now.session.tracks[0].lane.clips, before);
        Ok(())
    }
}
