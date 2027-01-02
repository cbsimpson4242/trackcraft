// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of inserts: plug-in files that are found, approved and put on a
//! track, and the small effects of its chain.
use super::*;
use crate::{
    audio::{
        automation::{Owner, Param},
        plugins::{self, Plugin},
    },
    bridge::Tool,
};

const FILES: &str = "Files";

#[derive(Default)]
pub(super) struct MixState {
    pub pending: Option<JoinHandle<Result<Vec<Plugin>>>>,
    classes: Vec<Plugin>,
    class: usize,
    target: (u64, usize),
    candidates: Vec<PathBuf>,
    pick: usize,
    confirm: Option<PathBuf>,
    param: usize,
    device: usize,
    /// What became of parts of an older project, until that was told.
    pub renewed: Option<crate::session::older::Report>,
}
impl MixState {
    /// Device of the chain that the insert controls work on.
    pub fn device(&self) -> usize {
        self.device
    }
    pub fn set_device(&mut self, k: usize) {
        self.device = k;
    }
}
fn index(x: usize, d: i32, n: usize) -> usize {
    (x as i32 + d).rem_euclid(n.max(1) as i32) as usize
}
fn file_name(p: &std::path::Path) -> String {
    let name = p.file_name().unwrap_or(p.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Studio {
    /// The parameter that control `k` sets.
    pub(super) fn mix_param(&self, k: usize) -> Option<Param> {
        if !matches!(k, 6 | 7) {
            return None;
        }
        let plugin = self.now.session.tracks.get(self.now.track)?;
        let plugin = plugin.lane.plugin.as_ref()?;
        Some(Param::Plugin {
            plugin: plugin.id().into(),
            id: plugin.params().get(self.mix.param)?.id,
        })
    }
    pub(super) fn mix_tick(&mut self) -> Result<()> {
        // Behind what the edit itself has to say.
        if self.drag.is_none() {
            if let Some(said) = self.mix.renewed.take() {
                // An edit of a curve alone does not tell playback of new buses.
                if self.play.is_some() {
                    self.rebuild()?;
                }
                self.renew_told(&said);
            }
        }
        if self.live.running
            || self.recording()
            || self.midi_recording()
            || self.drag.is_some()
            || !self.mix.pending.as_ref().is_some_and(|h| h.is_finished())
        {
            return Ok(());
        }
        let list = self
            .mix
            .pending
            .take()
            .unwrap()
            .join()
            .map_err(|_| anyhow::anyhow!("Plug-in worker stopped"))??;
        let (id, track) = self.mix.target;
        ensure!(
            id == self.now.id && track < self.now.session.tracks.len(),
            "Approved. Project changed, insert skipped"
        );
        if self.plugin_exchanged(&list)? || self.plugin_waited(&list)? {
            return Ok(());
        }
        self.mix.classes = list;
        let owner = self.plugin_goal(track);
        let index = self
            .mix
            .classes
            .iter()
            .position(|p| self.plugin_suits(owner, p))
            .unwrap_or(0);
        self.apply_class(owner, index, false)
    }
    /// Put a class of the checked file on a channel. `again` lets it take the
    /// place of the one before.
    fn apply_class(&mut self, owner: Owner, index: usize, again: bool) -> Result<()> {
        let plugin = self
            .mix
            .classes
            .get(index)
            .context("Trust and run a plug-in file first")?
            .clone();
        self.mix.param = 0;
        self.mix.class = index;
        let label = plugin.name();
        self.plugin_place(owner, plugin, again)?;
        self.status = if self.mix.classes.len() > 1 {
            format!(
                "{label}   •   Class {} of {}   •   Right-click Trust & run to change",
                index + 1,
                self.mix.classes.len()
            )
        } else {
            format!("Inserted {label}")
        };
        Ok(())
    }
    /// Check one plug-in that is known already, and put it on this track.
    pub(super) fn mix_check(&mut self, path: PathBuf, id: String) -> Result<()> {
        ensure!(self.mix.pending.is_none(), "Scan pending");
        self.mix.target = (self.now.id, self.now.track);
        self.plugin_waits();
        let check = move || Plugin::approve_one(&path, &id);
        self.mix.pending = Some(std::thread::spawn(plugins::carried(check)));
        Ok(())
    }
    pub(super) fn mix_has_files(&self) -> bool {
        !self.mix.candidates.is_empty()
    }
    pub(super) fn mix_find(&mut self) -> Result<()> {
        let m = &mut self.mix;
        m.candidates = plugins::candidates()?;
        m.pick = 0;
        self.status = format!(
            "{} candidates • select a file and review its path before running",
            m.candidates.len()
        );
        Ok(())
    }
    /// Have this file chosen, as if it had been found.
    pub(super) fn mix_choose(&mut self, path: PathBuf) -> Result<()> {
        if !self.mix_has_files() {
            self.mix_find()?;
        }
        let m = &mut self.mix;
        m.confirm = None;
        m.pick = match m.candidates.iter().position(|p| *p == path) {
            Some(i) => i,
            None => {
                m.candidates.push(path.clone());
                m.candidates.len() - 1
            }
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        self.status = format!("{name} was never approved   •   Trust & run checks it and adds it");
        Ok(())
    }
    pub(super) fn mix_tools(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let Some(track) = s.tracks.get(self.now.track) else {
            return vec![];
        };
        let l = &track.lane;
        let m = &self.mix;
        {
            let path = m.candidates.get(m.pick);
            let plugin = l.plugin.as_ref();
            let param = plugin.and_then(|p| p.params().get(m.param));
            let dev = l.chain.get(m.device);
            vec![
                tool(FILES, "Buses and sends", "Show", false),
                tool(FILES, "Find plugins", m.candidates.len(), false),
                tool(
                    FILES,
                    "File",
                    path.and_then(|p| p.file_name())
                        .map_or("—".into(), |p| p.to_string_lossy()),
                    false,
                ),
                tool(
                    FILES,
                    "Trust & run",
                    if m.pending.is_some() {
                        "Scanning"
                    } else if path.is_some() && path == m.confirm.as_ref() {
                        "Confirm"
                    } else {
                        "Review"
                    },
                    m.confirm.is_some(),
                ),
                tool(
                    "Plugin",
                    "Bypass",
                    plugin.map_or("Empty".into(), Plugin::name),
                    l.bypass,
                ),
                tool("Plugin", "Remove", "Detach", false),
                tool(
                    "Plugin",
                    "Parameter",
                    param.map_or("—", |p| p.name.as_str()),
                    false,
                ),
                tool(
                    "Plugin",
                    "Value",
                    param.map_or("—".into(), |p| format!("{:.4}", p.value)),
                    false,
                ),
                tool(
                    "Chain",
                    "Device",
                    dev.map_or("Empty".into(), |p| format!("{} {:?}", m.device + 1, p.fx)),
                    false,
                ),
                tool("Chain", "Bypass", "Toggle", dev.is_some_and(|p| !p.enabled)),
                tool("Chain", "Move", "±1", false),
                tool("Chain", "Remove", "Detach", false),
                tool("Add", "Filter", "+", false),
                tool("Add", "Drive", "+", false),
                tool("Add", "Delay", "+", false),
                tool("Add", "Editor / path", "Show", false),
            ]
        }
    }
    pub(super) fn mix_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let m = &mut self.mix;
        if k != 3 {
            m.confirm = None;
        }
        if k == 0 {
            return self.open_routing();
        }
        let l = &self
            .now
            .session
            .tracks
            .get(self.now.track)
            .context("Choose a track")?
            .lane;
        let dev = m.device;
        let param = m.param;
        match k {
            1 => self.mix_find()?,
            2 => {
                let name = |i: usize| file_name(&m.candidates[i]);
                m.pick = choices::pick(m.pick, d, m.candidates.len(), name)?;
                self.status = m
                    .candidates
                    .get(m.pick)
                    .context("Find plugins first")?
                    .display()
                    .to_string();
            }
            3 => {
                ensure!(m.pending.is_none(), "Scan pending");
                let path = m
                    .candidates
                    .get(m.pick)
                    .context("Find plugins first")?
                    .clone();
                if d < 0
                    && m.classes.len() > 1
                    && m.classes[0].path() == std::fs::canonicalize(&path)?
                {
                    let owner = self.plugin_goal(self.now.track);
                    let (all, now) = (&self.mix.classes, self.mix.class);
                    // Past those that this channel has no use for.
                    let mut next = (1..=all.len()).map(|d| index(now, d as i32, all.len()));
                    let next = next.find(|n| self.plugin_fits(owner, &all[*n]));
                    let next = next.context("Nothing in this file fits this channel")?;
                    return self.apply_class(owner, next, true);
                }
                // One that was approved before and has not changed since is known.
                if m.confirm.take().as_ref() != Some(&path) && !plugins::trusted(&path) {
                    self.status = format!(
                        "Runs with your permissions. Confirm only if trusted • {}",
                        path.display()
                    );
                    m.confirm = Some(path);
                } else {
                    m.target = (self.now.id, self.now.track);
                    let m = {
                        self.plugin_waits();
                        &mut self.mix
                    };
                    m.pending = Some(std::thread::spawn(move || Plugin::approve_all(&path)));
                    self.status = "Checking plugin in a helper process…".into();
                }
            }
            6 => {
                let all = l.plugin.as_ref().context("Attach a plugin")?.params();
                let row = |i: usize| choices::Row::new(&all[i].name).id(i as u64);
                m.param = choices::pick(param, d, all.len(), row)?;
            }
            8 => {
                let name = |i: usize| format!("{} {:?}", i + 1, l.chain[i].fx);
                m.device = choices::pick(dev, d, l.chain.len(), name)?;
            }
            15 if d > 0 => self.plugin_window_now()?,
            15 => {
                self.status = l
                    .plugin
                    .as_ref()
                    .context("No plugin")?
                    .path()
                    .display()
                    .to_string()
            }
            _ => {
                let mut selected = dev;
                self.change(|s, i, _| {
                    let l = &mut s.tracks[i].lane;
                    match k {
                        4 => {
                            ensure!(l.plugin.is_some(), "No plugin");
                            l.bypass = !l.bypass;
                        }
                        5 => {
                            l.plugin = None;
                            l.bypass = false;
                        }
                        7 => {
                            let plugin = l.plugin.as_mut().context("Attach a plugin")?;
                            let p = plugin.params().get(param).context("Select a parameter")?;
                            let step =
                                (p.max - p.min) / if p.steps == 0 { 100. } else { p.steps as f64 };
                            plugin.set(p.id, p.value + step * d as f64)?;
                        }
                        9..=11 => {
                            ensure!(dev < l.chain.len(), "Select a device");
                            if k == 9 {
                                l.chain[dev].enabled = !l.chain[dev].enabled;
                            }
                            if k == 10 {
                                selected = index(dev, d, l.chain.len());
                                l.chain.swap(dev, selected);
                            }
                            if k == 11 {
                                l.chain.remove(dev);
                                selected = dev.min(l.chain.len().saturating_sub(1));
                            }
                        }
                        12..=14 => {
                            ensure!(l.chain.len() < 8, "Eight devices per chain");
                            selected = l.chain.len();
                            l.chain
                                .push(Device::new([Fx::Filter, Fx::Drive, Fx::Delay][k - 12]));
                        }
                        _ => anyhow::bail!("Unknown control"),
                    }
                    Ok(())
                })?;
                self.mix.device = selected;
            }
        }
        Ok(())
    }
}
