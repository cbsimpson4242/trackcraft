// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param, Point, Shape},
        plugins::{self, Plugin},
    },
    bridge::Tool,
};

#[derive(Default)]
pub(super) struct MixState {
    pub pending: Option<JoinHandle<Result<Vec<Plugin>>>>,
    editing: Option<(std::sync::Arc<session::Media>, Plugin)>,
    classes: Vec<Plugin>,
    class: usize,
    target: (u64, usize),
    candidates: Vec<PathBuf>,
    pick: usize,
    confirm: Option<PathBuf>,
    param: usize,
    device: usize,
    inserts: bool,
    pan: bool,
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
impl Studio {
    /// The parameter that control `k` sets.
    pub(super) fn mix_param(&self, k: usize) -> Option<Param> {
        Some(match (self.mix.inserts, k) {
            (false, 4) => Param::Room,
            (false, 5) => Param::Tremolo,
            (false, 6) => Param::AutoPan,
            (true, 6 | 7) => {
                let plugin = self.now.session.tracks.get(self.now.track)?;
                let plugin = plugin.lane.plugin.as_ref()?;
                Param::Plugin {
                    plugin: plugin.id().into(),
                    id: plugin.params().get(self.mix.param)?.id,
                }
            }
            _ => return None,
        })
    }
    /// The page of inserts is open.
    pub(super) fn mix_inserts(&self) -> bool {
        self.mix.inserts
    }
    /// The envelope that the automation controls work on.
    fn mix_envelope(&self) -> (Owner, Param, Vec<Point>) {
        let owner = Owner::Track(self.now.track);
        let param = if self.mix.pan {
            Param::Pan
        } else {
            Param::Gain
        };
        let points = auto::points(&self.now.session, owner, &param).unwrap_or_default();
        (owner, param, points)
    }
    pub(super) fn mix_tick(&mut self) -> Result<()> {
        if self.live.running
            || self.recording()
            || self.midi_recording()
            || self.drag.is_some()
            || !self.mix.pending.as_ref().is_some_and(|h| h.is_finished())
        {
            return Ok(());
        }
        let edit = self.mix.editing.take();
        let mut list = self
            .mix
            .pending
            .take()
            .unwrap()
            .join()
            .map_err(|_| anyhow::anyhow!("Plug-in worker stopped"))??;
        let (id, track) = self.mix.target;
        if let Some((media, old)) = edit {
            let mut candidates = self.now.session.tracks.iter().enumerate().filter(|(_, t)| {
                std::sync::Arc::ptr_eq(&media, &t.media) && t.lane.plugin.as_ref() == Some(&old)
            });
            let index = candidates
                .next()
                .context("Insert changed while its editor was open. Current settings kept")?
                .0;
            ensure!(
                candidates.next().is_none(),
                "Ambiguous insert. Current settings kept"
            );
            let edited = list.pop().context("Editor returned no settings")?;
            if edited != old {
                self.change(|s, _, _| {
                    s.tracks[index].lane.plugin = Some(edited);
                    Ok(())
                })?;
                self.status = "Plug-in settings applied   •   Ctrl+Z to undo".into();
            }
        } else {
            ensure!(
                id == self.now.id && track < self.now.session.tracks.len(),
                "Approved. Project changed, insert skipped"
            );
            self.mix.classes = list;
            let midi = self.now.session.tracks[track].sequence().is_ok();
            let waiting = self.now.session.tracks[track].lane.plugin.as_ref();
            let classes = &self.mix.classes;
            let index = classes
                .iter()
                .position(|p| waiting.is_some_and(|w| w.id() == p.id()))
                .or_else(|| classes.iter().position(|p| p.instrument() == midi))
                .unwrap_or(0);
            self.apply_class(track, index)?;
        }
        Ok(())
    }
    fn apply_class(&mut self, track: usize, index: usize) -> Result<()> {
        let plugin = self
            .mix
            .classes
            .get(index)
            .context("Trust and run a plug-in file first")?
            .clone();
        ensure!(
            !plugin.instrument() || self.now.session.tracks[track].sequence().is_ok(),
            "Create a MIDI sequence before inserting an instrument"
        );
        self.mix.param = 0;
        self.mix.class = index;
        let label = plugin.name();
        self.change(|s, _, _| {
            // An imported project may have settings waiting for this plug-in.
            let old = s.tracks[track].lane.plugin.take();
            s.tracks[track].lane.plugin = Some(plugin.resuming(old.as_ref()));
            s.tracks[track].lane.bypass = false;
            Ok(())
        })?;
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
    pub(super) fn mix_tools(&self) -> Vec<Tool> {
        let s = &self.now.session;
        let Some(track) = s.tracks.get(self.now.track) else {
            return vec![];
        };
        let l = &track.lane;
        let m = &self.mix;
        let mut out = vec![tool(
            "Mix",
            "Page",
            if m.inserts { "Inserts" } else { "Routing" },
            false,
        )];
        if m.inserts {
            let path = m.candidates.get(m.pick);
            let plugin = l.plugin.as_ref();
            let param = plugin.and_then(|p| p.params().get(m.param));
            let dev = l.chain.get(m.device);
            out.extend([
                tool("Mix", "Find plugins", m.candidates.len(), false),
                tool(
                    "Mix",
                    "File",
                    path.and_then(|p| p.file_name())
                        .map_or("—".into(), |p| p.to_string_lossy()),
                    false,
                ),
                tool(
                    "Mix",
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
                tool(
                    "Add",
                    "Editor / path",
                    if m.editing.is_some() { "Open" } else { "Show" },
                    m.editing.is_some(),
                ),
            ]);
        } else {
            let (_, param, points) = self.mix_envelope();
            let at = points.iter().find(|p| p.at == self.cursor);
            let held = points.first().map_or(l.stepped, |p| p.shape == Shape::Hold);
            let show = |v: f32| if m.pan { v * 2. - 1. } else { v * 2. };
            let bent = points.iter().any(|p| matches!(p.shape, Shape::Curve(_)));
            debug_assert!(param.envelope());
            out.extend([
                tool("Mix", "Group", l.group + 1, false),
                tool(
                    "Mix",
                    "Route",
                    if l.bus {
                        "Group"
                    } else if l.duck {
                        "Duck"
                    } else {
                        "Master"
                    },
                    l.bus || l.duck,
                ),
                tool(
                    "Mix",
                    "Group gain",
                    format!("{:.0}%", s.group_gain(l.group) * 100.),
                    false,
                ),
                tool(
                    "Channel",
                    "Room send",
                    format!("{:.0}%", l.send * 100.),
                    l.send > 0.,
                ),
                tool(
                    "Channel",
                    "Tremolo",
                    format!("{:.0}%", l.depth * 100.),
                    l.depth > 0.,
                ),
                tool(
                    "Channel",
                    "Auto pan",
                    format!("{:.0}%", l.pan_depth * 100.),
                    l.pan_depth > 0.,
                ),
                tool("Channel", "Period", format!("{:.3} beats", l.period), false),
                tool(
                    "Automation",
                    "Target",
                    if m.pan { "Pan" } else { "Gain" },
                    false,
                ),
                tool(
                    "Automation",
                    "At cursor",
                    at.map_or("Add point".into(), |p| format!("{:.2}", show(p.value))),
                    at.is_some(),
                ),
                tool(
                    "Automation",
                    "Curve",
                    match (bent, held) {
                        (true, _) => "Curve",
                        (_, true) => "Hold",
                        _ => "Linear",
                    },
                    held,
                ),
                tool("Automation", "Points", points.len(), false),
                tool("Edit", "Previous", "‹", false),
                tool("Edit", "Next", "›", false),
                tool("Edit", "Remove point", "At cursor", false),
                tool("Edit", "Clear lane", "Reset", false),
            ]);
        }
        out
    }
    pub(super) fn mix_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let (owner, target, curve) = self.mix_envelope();
        let m = &mut self.mix;
        if k != 3 {
            m.confirm = None;
        }
        if k == 0 {
            m.inserts = !m.inserts;
            return Ok(());
        }
        let l = &self
            .now
            .session
            .tracks
            .get(self.now.track)
            .context("Choose a track")?
            .lane;
        let at = self.cursor;
        let pan = m.pan;
        let ins = m.inserts;
        let dev = m.device;
        let param = m.param;
        let points: Vec<_> = curve.iter().map(|p| p.at).collect();
        match (ins, k) {
            (true, 1) => {
                m.candidates = plugins::candidates()?;
                m.pick = 0;
                self.status = format!(
                    "{} candidates • select a file and review its path before running",
                    m.candidates.len()
                );
            }
            (true, 2) => {
                m.pick = index(m.pick, d, m.candidates.len());
                self.status = m
                    .candidates
                    .get(m.pick)
                    .context("Find plugins first")?
                    .display()
                    .to_string();
            }
            (true, 3) => {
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
                    let n = index(m.class, 1, m.classes.len());
                    return self.apply_class(self.now.track, n);
                }
                if m.confirm.take().as_ref() != Some(&path) {
                    self.status = format!(
                        "Runs with your permissions. Confirm only if trusted • {}",
                        path.display()
                    );
                    m.confirm = Some(path);
                } else {
                    m.target = (self.now.id, self.now.track);
                    m.pending = Some(std::thread::spawn(move || Plugin::approve_all(&path)));
                    self.status = "Checking plugin in a helper process…".into();
                }
            }
            (true, 6) => {
                m.param = index(
                    param,
                    d,
                    l.plugin.as_ref().context("Attach a plugin")?.params().len(),
                )
            }
            (true, 8) => m.device = index(dev, d, l.chain.len()),
            (true, 15) if d > 0 => {
                ensure!(
                    m.pending.is_none(),
                    "Close the plug-in editor or wait for scanning"
                );
                let plugin = l.plugin.clone().context("Insert a plug-in first")?;
                ensure!(
                    plugin.approved(),
                    "Review and approve this file before editing"
                );
                m.editing = Some((
                    self.now.session.tracks[self.now.track].media.clone(),
                    plugin.clone(),
                ));
                m.pending = Some(std::thread::spawn(move || plugin.edit().map(|p| vec![p])));
                self.status = "Close the plug-in window to apply edits".into();
            }
            (true, 15) => {
                self.status = l
                    .plugin
                    .as_ref()
                    .context("No plugin")?
                    .path()
                    .display()
                    .to_string()
            }
            (false, 8) => m.pan = !pan,
            (false, 11..=13) => {
                let x = match k {
                    11 => points.iter().min_by_key(|p| p.abs_diff(at)),
                    12 => points.iter().rev().find(|p| **p < at),
                    _ => points.iter().find(|p| **p > at),
                }
                .copied()
                .context("No point in this direction")?;
                self.pause()?;
                self.cursor = x.min(self.now.session.end());
                self.start = self.cursor.saturating_sub(self.span / 2);
            }
            _ => {
                let mut selected = dev;
                self.change(|s, i, _| {
                    let l = &mut s.tracks[i].lane;
                    match (ins, k) {
                        (true, 4) => {
                            ensure!(l.plugin.is_some(), "No plugin");
                            l.bypass = !l.bypass;
                        }
                        (true, 5) => {
                            l.plugin = None;
                            l.bypass = false;
                        }
                        (true, 7) => {
                            let plugin = l.plugin.as_mut().context("Attach a plugin")?;
                            let p = plugin.params().get(param).context("Select a parameter")?;
                            let step =
                                (p.max - p.min) / if p.steps == 0 { 100. } else { p.steps as f64 };
                            plugin.set(p.id, p.value + step * d as f64)?;
                        }
                        (true, 9..=11) => {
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
                        (true, 12..=14) => {
                            ensure!(l.chain.len() < 8, "Eight devices per chain");
                            selected = l.chain.len();
                            l.chain
                                .push(Device::new([Fx::Filter, Fx::Drive, Fx::Delay][k - 12]));
                        }
                        (false, 1) => {
                            l.group = index(l.group as usize, d, session::MAX_GROUPS) as u8
                        }
                        (false, 2) => {
                            let next = index(
                                if l.bus {
                                    1
                                } else if l.duck {
                                    2
                                } else {
                                    0
                                },
                                d,
                                3,
                            );
                            l.bus = next == 1;
                            l.duck = next == 2;
                        }
                        (false, 3) => {
                            let g = l.group as usize;
                            let gain = if g == 0 {
                                &mut s.bus_gain
                            } else {
                                if s.extra_groups.len() < g {
                                    s.extra_groups.resize(g, 1.);
                                }
                                &mut s.extra_groups[g - 1]
                            };
                            *gain = (*gain + d as f32 * 0.05).clamp(0., 2.);
                        }
                        (false, 4) => l.send = (l.send + d as f64 * 0.05).clamp(0., 1.),
                        (false, 5) => l.depth = (l.depth + d as f32 * 0.05).clamp(0., 1.),
                        (false, 6) => l.pan_depth = (l.pan_depth + d as f32 * 0.05).clamp(0., 1.),
                        (false, 7) => l.period = (l.period * 2f32.powi(d)).clamp(0.125, 16.),
                        (false, 9 | 10 | 14 | 15) => {
                            let mut pts = curve;
                            let held = pts.first().map_or(l.stepped, |p| p.shape == Shape::Hold);
                            let shape = |held| if held { Shape::Hold } else { Shape::Linear };
                            match k {
                                15 => pts.clear(),
                                14 => pts.retain(|p| p.at != at),
                                10 => {
                                    // Kept for the first points of an empty curve.
                                    if pts.is_empty() {
                                        l.stepped = !l.stepped;
                                    }
                                    pts.iter_mut().for_each(|p| p.shape = shape(!held));
                                }
                                _ => match pts.binary_search_by_key(&at, |p| p.at) {
                                    // A twentieth of the plain unit, as ever.
                                    Ok(j) => {
                                        let v = pts[j].value + d as f32 * 0.025;
                                        pts[j].value = v.clamp(0., 1.);
                                    }
                                    Err(j) => pts.insert(j, Point::new(at, 0.5, shape(held))),
                                },
                            }
                            auto::store(s, owner, &target, pts)?;
                        }
                        _ => anyhow::bail!("Unknown mix control"),
                    }
                    Ok(())
                })?;
                self.mix.device = selected;
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing_and_pan_automation_round_trip() -> Result<()> {
        let mut a = Studio::new(None)?;
        a.mix_tool(1, 1)?;
        a.mix_tool(2, 1)?;
        a.mix_tool(3, -1)?;
        a.mix_tool(8, 1)?;
        a.mix_tool(9, 1)?;
        a.mix_tool(9, -1)?;
        a.cursor = 500;
        a.mix_tool(9, 1)?;
        a.mix_tool(10, 1)?;
        a.mix_tool(0, 1)?;
        a.mix_tool(12, 1)?;
        a.mix_tool(10, -1)?;
        assert_eq!(a.mix_tools().len(), 16);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mix.tcs");
        a.now.session.save(&path, false)?;
        let loaded = Session::open(&path)?;
        assert_eq!(loaded.group_gain(1), 0.95);
        assert_eq!(loaded.tracks[0].lane.pan_curve, vec![(0, -0.05), (500, 0.)]);
        assert_eq!(loaded.tracks[0].lane, a.now.session.tracks[0].lane);
        Ok(())
    }
}
