// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::bridge::Tool;
/// How many workspaces can be stored.
pub(super) const STORED: usize = 4;
#[derive(Default)]
pub(super) struct Settings {
    slot: usize,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Workspace {
    dock: f32,
    snap: bool,
    looping: bool,
    io: audio::AudioConfig,
    compensation: i64,
    map: Vec<(u8, midi::Target)>,
    /// Panels and their sizes. Missing in workspaces from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<layout::Layout>,
}
/// Settings of a device as this program writes them.
pub(super) fn usable(io: &audio::AudioConfig) -> bool {
    io.channels <= 16
        && matches!(io.buffer, 0 | 64 | 128 | 256 | 512 | 1024 | 2048)
        && io.valid_rate()
        && io.outs.max(io.ins) as usize <= audio::io::ports::MOST
        && audio::io::joint::is_sane(&io.parts)
}
impl Studio {
    fn profile(&self) -> Result<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or(home()?.join(".config"));
        Ok(config
            .join("trackcraft")
            .join(format!("workspace-{}.json", self.timeline.slot + 1)))
    }
    fn save_profile(&self, path: &Path) -> Result<()> {
        let data = Workspace {
            dock: self.panel.dock,
            snap: self.touch_snaps(),
            looping: self.looping,
            io: self.panel.io.clone(),
            compensation: self.recorder().offset,
            map: self.midi.map.clone(),
            layout: Some(self.layout_kept()),
        };
        std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
        session::atomic_file(path, true, |file| {
            Ok(serde_json::to_writer_pretty(file, &data)?)
        })
    }
    fn restore_profile(&mut self, path: &Path) -> Result<()> {
        ensure!(self.play.is_none(), "Stop before switching devices");
        ensure!(path.metadata()?.len() < 65536, "Workspace file too large");
        let data: Workspace = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(
            usable(&data.io)
                && data.compensation.abs() <= record::Settings::FAR
                && (0.0..=8192.).contains(&data.dock)
                && data.layout.as_ref().is_none_or(layout::Layout::valid)
                && data.map.iter().all(|p| p.0 < 120 && p.0 != 64),
            "Invalid workspace"
        );
        self.panel.io = data.io;
        self.panel.output_rate = None;
        self.recorder_set(|r| r.offset = data.compensation);
        match data.layout {
            Some(l) => self.layout_take(l),
            None => self.panel.dock = data.dock,
        }
        self.panel.listen = false;
        self.snap = data.snap;
        self.looping = data.looping;
        self.midi.map = data.map;
        self.status = say("Workspace loaded • monitoring off").into();
        Ok(())
    }
    pub(super) fn timeline_tools(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let a = s.section(self.cursor);
        let key = self.key_here();
        let none = || say("None").to_string();
        vec![
            tool(
                "Section",
                "At cursor",
                told!("Bar {bar}", bar = a.bar),
                self.cursor == a.frame,
            ),
            tool(
                "Section",
                "Tempo",
                told!("{bpm} BPM", bpm = s.points()[s.point_at(self.cursor)].bpm),
                false,
            ),
            tool("Section", "Meter", a.signature(), false),
            tool("Section", "Remove", "Current", false),
            tool("Navigate", "Previous", "‹", false),
            tool("Navigate", "Next", "›", false),
            tool(
                "Navigate",
                "Go to start",
                told!("{what:.2} s", what = a.frame as f64 / RATE as f64),
                false,
            ),
            tool("Navigate", "Snap", "1/16", self.snap),
            tool("Workspace", "Profile", self.timeline.slot + 1, false),
            tool("Workspace", "Store settings", "Save", false),
            tool("Workspace", "Recall settings", "Load", false),
            tool("Workspace", "Dock height", "Reset", false),
            tool("Library", "My music", "Browse", false),
            tool("Library", "Recent takes", "Browse", false),
            tool("Library", "Recovery", "Browse", false),
            tool("Library", "Latest copy", "Recover", false),
            tool(
                crate::lang::twice::arm::TONALITY,
                "Root",
                key.map_or_else(none, |k| k.letter(k.root.into()).into()),
                key.is_some(),
            ),
            tool(
                crate::lang::twice::arm::TONALITY,
                "Scale",
                key.map_or_else(none, |k| k.scale().short.into()),
                key.is_some(),
            ),
            tool(crate::lang::twice::arm::TONALITY, "From list", "Choose", false),
            tool(crate::lang::twice::arm::TONALITY, "Remove key", "At cursor", false),
            tool("Tempo", "Type tempo", "Enter", false),
            tool("Tempo", "Beat unit", format!("1/{}", a.under), false),
            tool(
                "Tempo",
                "To next point",
                if a.steady() { "Jump" } else { "Ramp" },
                !a.steady(),
            ),
            tool(
                "Tempo",
                "Lane",
                if self.tempo.shown { "Shown" } else { "Hidden" },
                self.tempo.shown,
            ),
        ]
    }
    pub(super) fn timeline_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let s = &self.now.session;
        let at = self.cursor;
        let a = s.section(at);
        match k {
            0 => self.section_add()?,
            1 => self.tempo_nudge(d as f64)?,
            2 => self.section_step(d, 0)?,
            3 => self.section_remove()?,
            4 => self.tempo_step(-1)?,
            5 => self.tempo_step(1)?,
            6 => {
                self.pause()?;
                self.cursor = a.frame;
                self.start = a.frame.saturating_sub(self.span / 2);
            }
            7 => self.action(Snap)?,
            8 => self.timeline.slot = (self.timeline.slot as i32 + d).rem_euclid(STORED as i32) as usize,
            9 => {
                self.save_profile(&self.profile()?)?;
                self.status = said!(
                    "Workspace {slot} saved • devices, dock, snap, loop and CC map",
                    slot = self.timeline.slot + 1
                );
            }
            10 => self.restore_profile(&self.profile()?)?,
            11 => self.panel.dock = 0.,
            12 => self.browse(home()?.join("Music"))?,
            13 => self.browse(folder("Takes")?)?,
            14 => self.browse(folder("Recovery")?)?,
            15 => {
                ensure!(!self.busy(), "Wait for the current file to finish");
                let files = self.versions();
                let good = files.iter().find(|v| Session::open(&v.path).is_ok());
                let path = good.context("No readable recovery copy")?.path.clone();
                self.restore(&path)?;
            }
            16 => self.key_turn(roll::tools::Act::Root, d)?,
            17 => self.key_turn(roll::tools::Act::Scale, d)?,
            18 if d > 0 => self.key_choose()?,
            18 => self.key_change()?,
            19 => self.key_remove()?,
            20 => self.tempo_ask()?,
            21 => self.section_step(0, d)?,
            22 => self.tempo_ramp()?,
            23 => self.tempo_lane_toggle()?,
            _ => {}
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_and_workspace_round_trip() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.cursor = 96000;
        a.timeline_tool(0, 1)?;
        a.timeline_tool(1, -20)?;
        a.timeline_tool(2, -1)?;
        a.cursor += 86400;
        a.timeline_tool(0, 1)?;
        assert_eq!(a.now.session.section(a.cursor).bar, 3);
        assert_eq!(a.grid(103100.), 103200);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("map.tcs");
        a.now.session.save(&path, false)?;
        assert_eq!(Session::open(&path)?.sections(), a.now.session.sections());
        let file = dir.path().join("profile.json");
        a.panel.io.channels = 8;
        a.panel.dock = 345.;
        a.panel.io.rate = 88_200;
        a.save_profile(&file)?;
        a.panel.io.channels = 0;
        a.panel.io.rate = 0;
        a.panel.listen = true;
        a.restore_profile(&file)?;
        assert_eq!(a.panel.io.channels, 8);
        assert_eq!(a.panel.io.rate, 88_200);
        assert!(!a.panel.listen);
        // Profiles from before the device rate still load, and prefer 48 kHz.
        let text = std::fs::read_to_string(&file)?;
        let old: String = text.lines().filter(|l| !l.contains("rate")).collect();
        let old = old.replace("\"channels\": 8,", "\"channels\": 8");
        std::fs::write(&file, old)?;
        a.restore_profile(&file)?;
        assert_eq!((a.panel.io.channels, a.panel.io.rate), (8, 0));
        // One no device can run at is refused and changes nothing.
        std::fs::write(&file, text.replace("88200", "12345"))?;
        assert!(a.restore_profile(&file).is_err());
        assert_eq!(a.panel.io.rate, 0);
        a.timeline_tool(3, 1)?;
        assert_eq!(a.now.session.sections().len(), 2);
        a.action(Undo)?;
        assert_eq!(a.now.session.sections().len(), 3);
        Ok(())
    }
}
