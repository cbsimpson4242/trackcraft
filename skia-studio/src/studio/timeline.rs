// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::bridge::Tool;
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
    compensation: u64,
    map: Vec<(u8, midi::Target)>,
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
            snap: self.snap,
            looping: self.looping,
            io: self.panel.io.clone(),
            compensation: self.panel.compensation,
            map: self.midi.map.clone(),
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
            data.io.channels <= 16
                && matches!(data.io.buffer, 0 | 128 | 256 | 512 | 1024)
                && data.io.valid_rate()
                && data.compensation <= RATE as u64
                && (0.0..=8192.).contains(&data.dock)
                && data.map.iter().all(|p| p.0 < 120 && p.0 != 64),
            "Invalid workspace"
        );
        self.panel.io = data.io;
        self.panel.output_rate = None;
        self.panel.compensation = data.compensation;
        self.panel.dock = data.dock;
        self.panel.listen = false;
        self.snap = data.snap;
        self.looping = data.looping;
        self.midi.map = data.map;
        self.status = "Workspace loaded • monitoring off".into();
        Ok(())
    }
    pub(super) fn timeline_tools(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let a = s.section(self.cursor);
        vec![
            tool(
                "Section",
                "At cursor",
                format!("Bar {}", a.bar),
                self.cursor == a.frame,
            ),
            tool("Section", "Tempo", format!("{} BPM", a.bpm), false),
            tool("Section", "Meter", format!("{}/4", a.meter), false),
            tool("Section", "Remove", "Current", false),
            tool("Navigate", "Previous", "‹", false),
            tool("Navigate", "Next", "›", false),
            tool(
                "Navigate",
                "Go to start",
                format!("{:.2} s", a.frame as f64 / RATE as f64),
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
        ]
    }
    pub(super) fn timeline_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let s = &self.now.session;
        let at = self.cursor;
        let a = s.section(at);
        match k {
            0..=2 => self.change(|s, _, _| {
                s.timing(session::Marker {
                    frame: if k == 0 { at } else { a.frame },
                    bpm: (a.bpm as i32 + if k == 1 { d } else { 0 }).clamp(30, 300) as u32,
                    meter: (a.meter as i32 + if k == 2 { d } else { 0 }).clamp(1, 16) as u8,
                })
            })?,
            3 => self.change(|s, _, _| {
                ensure!(a.frame != 0, "Keep the first section");
                s.markers.retain(|p| p.frame != a.frame);
                Ok(())
            })?,
            4..=6 => {
                let frame = match k {
                    4 => s
                        .markers
                        .iter()
                        .rev()
                        .find(|m| m.frame < at)
                        .map_or(0, |m| m.frame),
                    5 => {
                        s.markers
                            .iter()
                            .find(|m| m.frame > at)
                            .context("No later section")?
                            .frame
                    }
                    _ => a.frame,
                };
                self.pause()?;
                self.cursor = frame;
                self.start = frame.saturating_sub(self.span / 2);
            }
            7 => self.action(Snap)?,
            8 => self.timeline.slot = (self.timeline.slot as i32 + d).rem_euclid(4) as usize,
            9 => {
                self.save_profile(&self.profile()?)?;
                self.status = format!(
                    "Workspace {} saved • devices, dock, snap, loop and CC map",
                    self.timeline.slot + 1
                );
            }
            10 => self.restore_profile(&self.profile()?)?,
            11 => self.panel.dock = 0.,
            12 => self.browse(home()?.join("Music"))?,
            13 => self.browse(folder("Takes")?)?,
            14 => self.browse(folder("Recovery")?)?,
            15 => {
                ensure!(!self.busy() && !self.dirty(), "Save current work first");
                let mut files: Vec<_> = std::fs::read_dir(folder("Recovery")?)?
                    .flatten()
                    .filter(|p| p.path().extension().is_some_and(|s| s == "tcs"))
                    .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p.path())))
                    .collect();
                files.sort_unstable();
                let (path, mut app) = files
                    .into_iter()
                    .rev()
                    .find_map(|(_, p)| Some((p.clone(), Self::new(Some(&p)).ok()?)))
                    .context("No readable recovery copy")?;
                app.status = format!("Recovered {} • Ctrl+S saves a new copy", path.display());
                app.saved = u64::MAX;
                self.replace_session(app);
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
        assert_eq!(a.now.session.markers.len(), 1);
        a.action(Undo)?;
        assert_eq!(a.now.session.markers.len(), 2);
        Ok(())
    }
}
