// SPDX-License-Identifier: GPL-3.0-or-later
//! Linux CLAP and VST3 stereo inserts and instruments.
//!
//! Plugin code never runs in this process. Every instance (and every scan)
//! lives in its own child: this executable started with [`HELPER`], speaking a
//! framed protocol over a socket. A crash, hang or non-finite output turns into
//! an error on [`Host`]; the session in memory is never touched by a plugin.
//! This is crash isolation, not a security sandbox: an approved plugin runs with
//! the user's privileges.
//!
//! A session only *names* a plugin. It can be loaded solely when the local
//! approval list, written by [`Plugin::approve`] after an explicit user action,
//! holds that path and the binary is unchanged since then.
//!
//! Instruments receive sample-accurate notes on one channel. Their mono or stereo
//! main output is heard and further outputs are discarded.
//!
//! Notes with curves are followed while they are held, as note expressions, or
//! as channels of their own in a plugin that takes MIDI or maps it.
//!
//! Limits: 48 kHz, blocks of 1 to 256 frames, stereo main output, and for effects
//! a stereo main input. There are no MIDI controllers or sidechain feeds. Automated parameters arrive with their frame within the
//! block, at most sixteen frames apart while they move.
//! [`Plugin::edit`] shows a plugin's own editor in an X11 window that belongs to
//! another child. Floating CLAP editors and display scaling are not supported.
//! Latency is reported but not compensated, tails end with the arrangement, at
//! most 256 parameters are listed and plugin state is limited to 1 MiB.
use super::{
    automation::{Dial, Line, Visit},
    notes::Touch,
};
use crate::session::{control::Book, expression::Lane};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read, Write},
    os::{
        fd::OwnedFd,
        unix::{fs::MetadataExt, net::UnixStream, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

mod clap;
mod editor;
mod helper;
mod spread;
#[cfg(test)]
mod tests;
mod vst3;

/// Hidden argument that turns the executable into a plugin child process.
const HELPER: &str = "--trackcraft-plugin-helper";
const MAX_FRAMES: usize = 256;
const MAX_PARAMS: usize = 256;
const MAX_STATE: usize = 1 << 20;
const MAX_MESSAGE: usize = 4 << 20;
const MAX_CLASSES: usize = 64;
/// Note events in one block.
const MAX_NOTES: usize = 4096;
/// Movements of notes in one block.
const MAX_TOUCHES: usize = 16384;
/// Parameter changes in one block.
const MAX_CHANGES: usize = MAX_PARAMS * MAX_FRAMES;
const OPEN_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 20 });
const BLOCK_TIMEOUT: Duration = Duration::from_secs(2);

/// Call first in `main`; return immediately when it says true.
pub fn run_helper() -> bool {
    if std::env::args_os().nth(1).is_none_or(|a| a != HELPER) {
        return false;
    }
    helper::run();
    true
}

/// One adjustable parameter. CLAP values are plain, VST3 values normalized.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub id: u32,
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// Number of discrete steps, or zero for a continuous control.
    #[serde(default)]
    pub steps: u32,
    /// The value contained in the saved state. Only a differing `value` is sent.
    pub base: f64,
    pub value: f64,
}

/// Everything a session stores about an insert.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    path: PathBuf,
    /// CLAP plugin id, or the VST3 class id in hexadecimal.
    id: String,
    label: String,
    #[serde(default)]
    params: Vec<Param>,
    /// Base64 of the plugin's own opaque state.
    #[serde(default)]
    state: String,
    /// Makes sound from notes. Left out of effects, so their documents are unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    instrument: bool,
    /// Pages of remote controls, where they are not the usual ones.
    #[serde(default, skip_serializing_if = "Book::is_empty")]
    pub remotes: Book,
}

#[derive(Serialize, Deserialize)]
struct Class {
    id: String,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct OpenRequest {
    mark: Mark,
    id: String,
    state: String,
    changes: Vec<(u32, f64)>,
    /// Needs a display; the plugin is told that it may show its editor.
    editor: bool,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    params: Vec<Param>,
    state: String,
}

#[allow(dead_code)]
impl Plugin {
    pub fn name(&self) -> String {
        self.label.clone()
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// The plugin's own identifier within its file.
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn params(&self) -> &[Param] {
        &self.params
    }
    /// True for a plugin played with [`Host::process_notes`].
    pub fn instrument(&self) -> bool {
        self.instrument
    }

    /// A plugin as another program's project describes it. Nothing is run, and
    /// it can only be used once the user approves a file on this computer.
    pub fn received(
        path: PathBuf,
        id: String,
        label: String,
        params: Vec<Param>,
        state: &[u8],
        instrument: bool,
    ) -> Result<Self> {
        let known = |p: &Param| {
            [p.min, p.max, p.base, p.value]
                .iter()
                .all(|x| x.is_finite())
                && p.min <= p.value
                && p.value <= p.max
                && p.min <= p.base
                && p.base <= p.max
        };
        ensure!(
            params.len() <= MAX_PARAMS && params.iter().all(known) && state.len() <= MAX_STATE,
            "The plugin's settings are too large or damaged"
        );
        Ok(Self {
            path,
            id,
            label,
            params,
            state: encode(state),
            instrument,
            remotes: Book::default(),
        })
    }
    /// The plugin's own opaque state.
    pub fn state(&self) -> Result<Vec<u8>> {
        decode(&self.state)
    }
    /// This plugin with the settings that `old` had, if both are the same one
    /// and `old` only waited for a file.
    pub fn resuming(mut self, old: Option<&Self>) -> Self {
        if let Some(old) = old.filter(|o| o.id == self.id && !o.approved()) {
            self.state.clone_from(&old.state);
            self.remotes.clone_from(&old.remotes);
            for p in &mut self.params {
                if let Some(o) = old.params.iter().find(|o| o.id == p.id) {
                    p.base = o.base.clamp(p.min, p.max);
                    p.value = o.value.clamp(p.min, p.max);
                }
            }
        }
        self
    }

    /// Stores a parameter value for the next [`Host::open`]. Mirror it with
    /// [`Host::set`] to hear it on an instance that is already running.
    pub fn set(&mut self, id: u32, value: f64) -> Result<()> {
        let p = self
            .params
            .iter_mut()
            .find(|p| p.id == id)
            .context("Unknown plugin parameter")?;
        ensure!(value.is_finite(), "Plugin parameters must be finite");
        p.value = value.clamp(p.min, p.max);
        Ok(())
    }

    /// True when the user approved this exact binary on this computer. Reads one
    /// small file and never runs the plugin.
    pub fn approved(&self) -> bool {
        self.check().is_ok()
    }

    fn check(&self) -> Result<Mark> {
        ensure!(
            self.path.is_absolute() && fs::canonicalize(&self.path)? == self.path,
            "The plugin path is not canonical"
        );
        let mark = Mark::of(&self.path)?;
        ensure!(
            approvals()?.contains(&mark),
            "{} is not approved on this computer. Approve the plugin before using it",
            self.label
        );
        Ok(mark)
    }

    /// Runs the plugin in a child and, if an effect or instrument works, approves its
    /// binary. Call only for an explicit user choice, away from the UI thread:
    /// a misbehaving plugin can take until the timeout.
    pub fn approve(path: &Path) -> Result<Plugin> {
        Self::inspect(path, None, true)?
            .into_iter()
            .next()
            .context("No stereo effect or instrument found")
    }

    /// As [`Self::approve`], returning every usable plugin in the file.
    pub fn approve_all(path: &Path) -> Result<Vec<Plugin>> {
        Self::inspect(path, None, false)
    }

    /// Approves the plugin named by a received session and keeps the session's
    /// state and parameters. Requires the same explicit user action.
    pub fn approve_existing(&self) -> Result<()> {
        let path = fs::canonicalize(&self.path)?;
        ensure!(path == self.path, "The plugin path is not canonical");
        Self::inspect(&path, Some(&self.id), true).map(drop)
    }

    pub fn revoke(&self) -> Result<()> {
        update_approvals(|list| list.retain(|m| m.path != self.path))
    }

    /// Runs an approved plugin briefly to fold parameter changes into its state.
    /// Optional: `set` alone already persists.
    pub fn refresh(&self) -> Result<Plugin> {
        let mut host = Host::open(self)?;
        host.process(&mut [0.; 2 * MAX_FRAMES])?;
        host.snapshot(self.path.clone(), self.id.clone(), self.label.clone())
            .map(|p| self.lend(p))
    }

    /// Shows the plugin's own editor in a separate window and returns the edited
    /// settings once the user closes it. Call only for an explicit user choice, on
    /// a thread of its own: this blocks for as long as the user edits. Opening and
    /// closing are limited in time.
    ///
    /// The window belongs to a fresh child process, which plays only silence, so a
    /// running [`Host`] is unaffected until it is reopened with the result. On an
    /// error, such as a crash, the settings in `self` remain valid.
    pub fn edit(&self) -> Result<Plugin> {
        let mut host = Host::launch(self, true)?;
        host.show(&self.label)
            .with_context(|| format!("Cannot show the editor of {}", self.label))?;
        host.link.request(helper::RUN, &[], None)?;
        host.link.request(helper::DETACH, &[], OPEN_TIMEOUT)?;
        // The first block delivers the last edits to the sound. The second gives the
        // plugin the main thread, should it have asked for it.
        for _ in 0..2 {
            host.process(&mut [0.; 2 * MAX_FRAMES])?;
        }
        host.snapshot(self.path.clone(), self.id.clone(), self.label.clone())
            .map(|p| self.lend(p))
    }

    /// Its own pages for another state of it.
    fn lend(&self, p: Plugin) -> Plugin {
        Plugin {
            remotes: self.remotes.clone(),
            ..p
        }
    }

    fn inspect(path: &Path, only: Option<&str>, first: bool) -> Result<Vec<Plugin>> {
        let path = fs::canonicalize(path).context("Plugin not found")?;
        ensure!(path.to_str().is_some(), "The plugin path is not UTF-8");
        let mark = Mark::of(&path)?;
        let mut link = Link::spawn()?;
        let reply = link.request(helper::SCAN, &serde_json::to_vec(&mark)?, OPEN_TIMEOUT)?;
        let classes: Vec<Class> = serde_json::from_slice(reply)?;
        drop(link);
        let mut found = vec![];
        let mut problem = anyhow!("No matching plugin found");
        for class in classes {
            if only.is_some_and(|id| id != class.id) {
                continue;
            }
            let test = || -> Result<Plugin> {
                let mut host = Host::start(&OpenRequest {
                    mark: mark.clone(),
                    id: class.id.clone(),
                    state: String::new(),
                    changes: vec![],
                    editor: false,
                })?;
                host.process(&mut [0.; 2 * MAX_FRAMES])?;
                host.snapshot(path.clone(), class.id.clone(), class.name.clone())
            };
            match test() {
                Ok(p) => {
                    found.push(p);
                    if first {
                        break;
                    }
                }
                Err(e) => problem = e.context(class.name),
            }
        }
        if found.is_empty() {
            return Err(problem.context("The file has no usable stereo effect or instrument"));
        }
        ensure!(
            Mark::of(&path)? == mark,
            "The plugin changed while it was being checked"
        );
        update_approvals(|list| {
            list.retain(|m| m.path != path);
            list.push(mark);
        })?;
        Ok(found)
    }
}

/// Identity of an approved binary. The kernel maintains ctime, so an edited or
/// replaced file needs a new approval even when its size and mtime are forged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Mark {
    path: PathBuf,
    binary: PathBuf,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
impl Mark {
    fn of(path: &Path) -> Result<Self> {
        let binary = binary(path)?;
        let m = fs::metadata(&binary)?;
        ensure!(m.is_file(), "The plugin binary is not a regular file");
        Ok(Self {
            path: path.into(),
            binary,
            inode: m.ino(),
            size: m.size(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }
}

fn kind(path: &Path) -> Option<&str> {
    path.extension()?
        .to_str()
        .filter(|x| matches!(*x, "clap" | "vst3"))
}

/// The shared object behind a plugin path, found without loading anything.
fn binary(path: &Path) -> Result<PathBuf> {
    let kind = kind(path).context("Choose a .clap or .vst3 plugin")?;
    if path.is_file() {
        return Ok(path.into());
    }
    ensure!(kind == "vst3" && path.is_dir(), "Plugin not found");
    let dir = path.join(format!("Contents/{}-linux", std::env::consts::ARCH));
    if let Some(stem) = path.file_stem() {
        let mut name = stem.to_os_string();
        name.push(".so");
        if dir.join(&name).is_file() {
            return Ok(dir.join(name));
        }
    }
    let mut all: Vec<_> = fs::read_dir(&dir)
        .context("The VST3 bundle has no Linux binary for this processor")?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "so") && p.is_file())
        .collect();
    all.sort();
    all.into_iter()
        .next()
        .context("The VST3 bundle has no Linux binary for this processor")
}

/// Installed plugin paths in a stable order. Only reads directories.
pub fn candidates() -> Result<Vec<PathBuf>> {
    let mut roots = vec![];
    for (kind, variable) in [("clap", "CLAP_PATH"), ("vst3", "VST3_PATH")] {
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(PathBuf::from(home).join(format!(".{kind}")));
        }
        for lib in ["/usr/lib", "/usr/local/lib", "/usr/lib64"] {
            roots.push(Path::new(lib).join(kind));
        }
        roots.push(format!("/usr/lib/{}-linux-gnu/{kind}", std::env::consts::ARCH).into());
        if let Some(extra) = std::env::var_os(variable) {
            roots.extend(std::env::split_paths(&extra).filter(|p| p.is_absolute()));
        }
    }
    Ok(find(&roots))
}

fn find(roots: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(path: &Path, depth: u8, budget: &mut usize, out: &mut BTreeSet<PathBuf>) {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        let mut paths: Vec<_> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
        paths.sort();
        for path in paths {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            if kind(&path).is_some() {
                // Skips bundles without a binary for this architecture.
                if binary(&path).is_ok() {
                    out.extend(fs::canonicalize(&path).ok().filter(|p| kind(p).is_some()));
                }
            } else if depth > 0 && path.is_dir() {
                walk(&path, depth - 1, budget, out);
            }
        }
    }
    let mut out = BTreeSet::new();
    let mut budget = 20_000;
    for root in roots {
        walk(root, 4, &mut budget, &mut out);
    }
    out.into_iter().collect()
}

#[cfg(test)]
thread_local! {
    static CONFIG: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
thread_local! {
    static DISPLAY: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
/// Tests never see the user's approvals; each test thread names its own folder.
#[cfg(test)]
pub(crate) fn use_config(dir: &Path) {
    CONFIG.with(|c| *c.borrow_mut() = Some(dir.into()));
}
#[cfg(test)]
fn config() -> Result<PathBuf> {
    CONFIG
        .with(|c| c.borrow().clone())
        .context("The test did not set an approval folder")
}
#[cfg(not(test))]
fn config() -> Result<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
        .map(|p| p.join("trackcraft"))
        .context("No configuration folder")
}

fn approvals() -> Result<Vec<Mark>> {
    match fs::read(config()?.join("approved-plugins.json")) {
        Ok(data) => serde_json::from_slice(&data).context("The plugin approval list is damaged"),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e).context("Cannot read the plugin approval list"),
    }
}

fn update_approvals(edit: impl FnOnce(&mut Vec<Mark>)) -> Result<()> {
    let dir = config()?;
    fs::create_dir_all(&dir)?;
    // Released when closed. Serializes concurrent TrackCraft windows.
    let lock = fs::File::create(dir.join("approved-plugins.lock"))?;
    lock.lock()?;
    let mut list = approvals()?;
    edit(&mut list);
    list.sort_by(|a, b| a.path.cmp(&b.path));
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(&serde_json::to_vec_pretty(&list)?)?;
    file.as_file().sync_all()?;
    file.persist(dir.join("approved-plugins.json"))?;
    Ok(())
}

/// A running plugin instance in its own process.
pub struct Host {
    link: Link,
    latency: u32,
    instrument: bool,
    message: Vec<u8>,
    /// Timeline frame of the next block.
    frame: u64,
    dials: Vec<Dial>,
}

#[allow(dead_code)]
impl Host {
    /// Starts an approved plugin with its saved state and parameters.
    pub fn open(plugin: &Plugin) -> Result<Self> {
        Self::launch(plugin, false)
    }

    fn launch(plugin: &Plugin, editor: bool) -> Result<Self> {
        let mark = plugin.check()?;
        ensure!(
            plugin.params.len() <= MAX_PARAMS && plugin.state.len() <= MAX_STATE.div_ceil(3) * 4,
            "The saved plugin settings are too large"
        );
        let host = Self::start(&OpenRequest {
            mark,
            id: plugin.id.clone(),
            state: plugin.state.clone(),
            changes: plugin
                .params
                .iter()
                .filter(|p| p.value != p.base)
                .map(|p| (p.id, p.value))
                .collect(),
            editor,
        })
        .with_context(|| format!("Cannot open {}", plugin.label))?;
        ensure!(
            host.instrument || !plugin.instrument,
            "{} is not an instrument",
            plugin.label
        );
        Ok(host)
    }

    fn start(request: &OpenRequest) -> Result<Self> {
        let mut link = Link::spawn()?;
        let reply = link.request(helper::OPEN, &serde_json::to_vec(request)?, OPEN_TIMEOUT)?;
        let (latency, instrument) = reply.split_at_checked(4).context("Invalid plugin reply")?;
        let latency = u32::from_ne_bytes(latency.try_into()?);
        let instrument = instrument == [1];
        Ok(Self {
            link,
            latency,
            instrument,
            message: Vec::with_capacity(MAX_FRAMES * 8 + 1024),
            frame: 0,
            dials: vec![],
        })
    }

    /// Put curves on the plugin's parameters. They follow the position given
    /// by [`Self::timing`] or [`Self::locate`].
    pub(super) fn bind(&mut self, lines: impl IntoIterator<Item = Line>, plugin: &Plugin) {
        let dials = lines.into_iter().filter_map(|l| Dial::new(l, plugin));
        self.dials.extend(dials);
        self.dials.truncate(MAX_PARAMS);
        self.message.reserve(self.dials.len() * MAX_FRAMES * 14);
    }
    pub(super) fn visit(&mut self, f: Visit) {
        self.dials.iter_mut().for_each(|d| f(d.line()));
    }

    fn show(&mut self, title: &str) -> Result<()> {
        self.link
            .request(helper::EDIT, title.as_bytes(), OPEN_TIMEOUT)
            .map(drop)
    }

    /// Delay in frames reported on opening. The host does not compensate it.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Processes 1 to 256 interleaved stereo frames in place. On error `pcm` is
    /// unchanged, the child is gone and every later call fails.
    pub fn process(&mut self, pcm: &mut [f32]) -> Result<()> {
        self.process_notes(pcm, &[])
    }

    /// As [`Self::process`], playing `events` on an instrument. Each is a frame
    /// offset within this block, a key and a velocity, both 0 to 127; velocity
    /// zero releases the key. Events at one offset keep their order. Keys sound
    /// until released, or until [`Self::locate`] releases all of them.
    ///
    /// An instrument replaces `pcm`. Pass silence: the few instruments with a
    /// stereo main input, such as vocoders, process what `pcm` contains.
    pub fn process_notes(&mut self, pcm: &mut [f32], events: &[(u16, u8, u8)]) -> Result<()> {
        self.process_touched(pcm, events, &[])
    }

    /// As [`Self::process_notes`], with what the held notes do meanwhile, in
    /// time order.
    pub fn process_touched(
        &mut self,
        pcm: &mut [f32],
        events: &[(u16, u8, u8)],
        touches: &[Touch],
    ) -> Result<()> {
        ensure!(
            pcm.len().is_multiple_of(2) && (1..=MAX_FRAMES).contains(&(pcm.len() / 2)),
            "Plugin blocks must have 1 to 256 stereo frames"
        );
        ensure!(
            events.is_empty() || self.instrument,
            "Only instruments play notes"
        );
        ensure!(events.len() <= MAX_NOTES, "Too many notes in one block");
        ensure!(
            events
                .iter()
                .all(|&(at, key, velocity)| usize::from(at) < pcm.len() / 2
                    && key < 128
                    && velocity < 128),
            "Invalid plugin note"
        );
        // Layout: with curves, the number of parameter changes and each one's
        // frame, id and value in time order. Then the number of events, the
        // events in time order, and interleaved audio.
        let message = &mut self.message;
        message.clear();
        let frames = pcm.len() / 2;
        // Whatever moves goes ahead of all that, before the operation it is
        // meant for.
        let touches = &touches[..touches.len().min(MAX_TOUCHES)];
        let touched = !touches.is_empty() && self.instrument;
        if touched {
            message.extend((touches.len() as u32).to_ne_bytes());
            for t in touches {
                message.extend(t.at.to_ne_bytes());
                message.extend([t.key, t.lane as u8]);
                message.extend(t.value.to_ne_bytes());
            }
            message.push(if self.dials.is_empty() {
                helper::PROCESS
            } else {
                helper::AUTOMATE
            });
        }
        let head = message.len();
        let op = if self.dials.is_empty() {
            helper::PROCESS
        } else {
            message.extend([0; 4]);
            let mut count = 0u32;
            for at in 0..frames {
                for d in &mut self.dials {
                    if let Some(value) = d.change(self.frame + at as u64, at + 1 == frames) {
                        message.extend((at as u16).to_ne_bytes());
                        message.extend(d.id.to_ne_bytes());
                        message.extend(value.to_ne_bytes());
                        count += 1;
                    }
                }
            }
            message[head..head + 4].copy_from_slice(&count.to_ne_bytes());
            helper::AUTOMATE
        };
        let op = if touched { helper::EXPRESS } else { op };
        self.frame += frames as u64;
        message.extend((events.len() as u32).to_ne_bytes());
        let mut add = |&(at, key, velocity): &(u16, u8, u8)| {
            message.extend(at.to_ne_bytes());
            message.extend([key, velocity]);
        };
        if events.is_sorted_by_key(|e| e.0) {
            events.iter().for_each(&mut add);
        } else {
            let mut sorted = events.to_vec();
            sorted.sort_by_key(|e| e.0);
            sorted.iter().for_each(&mut add);
        }
        message.extend(pcm.iter().flat_map(|x| x.to_ne_bytes()));
        let reply = self.link.request(op, &self.message, BLOCK_TIMEOUT)?;
        ensure!(
            reply.len() == pcm.len() * 4,
            "Plugin returned a partial block"
        );
        for (x, bytes) in pcm.iter_mut().zip(reply.chunks_exact(4)) {
            *x = f32::from_ne_bytes(bytes.try_into().unwrap());
        }
        Ok(())
    }

    /// Changes a parameter from the start of the next block.
    pub fn set(&mut self, id: u32, value: f64) -> Result<()> {
        ensure!(value.is_finite(), "Plugin parameters must be finite");
        let mut data = id.to_ne_bytes().to_vec();
        data.extend(value.to_ne_bytes());
        self.link
            .request(helper::SET, &data, BLOCK_TIMEOUT)
            .map(drop)
    }

    /// Clears delay lines, releases every key and sets the musical position. Use at start, after a
    /// seek and when a loop wraps; later blocks advance the position.
    pub fn locate(&mut self, frame: u64, bpm: f64) -> Result<()> {
        ensure!(bpm.is_finite() && bpm > 0., "Invalid plugin tempo");
        self.frame = frame;
        self.dials.iter_mut().for_each(Dial::renew);
        let mut data = frame.to_ne_bytes().to_vec();
        data.extend(bpm.to_ne_bytes());
        self.link
            .request(helper::LOCATE, &data, BLOCK_TIMEOUT)
            .map(drop)
    }

    pub(super) fn timing(
        &mut self,
        at: u64,
        s: crate::session::Section,
        reset: bool,
    ) -> Result<()> {
        self.moved(at, at, s, reset)
    }
    /// The same while curves are read at frame `now`, ahead of the sound that
    /// arrives here from frame `at`.
    pub(super) fn moved(
        &mut self,
        now: u64,
        at: u64,
        s: crate::session::Section,
        reset: bool,
    ) -> Result<()> {
        self.frame = now;
        if reset {
            self.dials.iter_mut().for_each(Dial::renew);
        }
        let mut data = at.to_ne_bytes().to_vec();
        data.extend((s.bpm as f64).to_ne_bytes());
        data.extend(s.frame.to_ne_bytes());
        data.extend(s.beats.to_ne_bytes());
        data.extend((s.bar - 1).to_ne_bytes());
        data.extend([s.meter, reset as u8]);
        self.link
            .request(helper::LOCATE, &data, BLOCK_TIMEOUT)
            .map(drop)
    }
    fn snapshot(&mut self, path: PathBuf, id: String, label: String) -> Result<Plugin> {
        let reply = self.link.request(helper::SNAPSHOT, &[], OPEN_TIMEOUT)?;
        let Snapshot { params, state } = serde_json::from_slice(reply)?;
        Ok(Plugin {
            path,
            id,
            label,
            params,
            state,
            instrument: self.instrument,
            remotes: Book::default(),
        })
    }
}

/// Parent side of the child connection. The first failure ends the child.
struct Link {
    child: Child,
    socket: UnixStream,
    reply: Vec<u8>,
    failed: bool,
}
impl Link {
    fn spawn() -> Result<Self> {
        let (socket, other) = UnixStream::pair()?;
        let exe = std::env::current_exe().context("Cannot locate TrackCraft")?;
        let mut command = Command::new(exe);
        #[cfg(not(test))]
        command.arg(HELPER);
        // The test harness owns `main`, so a dedicated test acts as the helper.
        #[cfg(test)]
        {
            let module = module_path!().split_once("::").unwrap().1;
            command
                .args(["--exact", &format!("{module}::tests::helper_entry")])
                .env("TRACKCRAFT_PLUGIN_HELPER", "1");
            // Tests never open windows on the user's desktop.
            match DISPLAY.with(|d| d.borrow().clone()) {
                Some(display) => command.env("DISPLAY", display),
                None => command.env_remove("DISPLAY"),
            };
        }
        // A plugin's console output cannot reach the protocol on descriptor 0.
        let child = command
            .stdin(Stdio::from(OwnedFd::from(other)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("Cannot start the plugin process")?;
        Ok(Self {
            child,
            socket,
            reply: vec![],
            failed: false,
        })
    }

    /// Without a limit, waits for the reply for as long as the child lives.
    fn request(
        &mut self,
        op: u8,
        data: &[u8],
        limit: impl Into<Option<Duration>>,
    ) -> Result<&[u8]> {
        ensure!(
            !self.failed,
            "The plugin stopped earlier. Restart playback to reload it"
        );
        if let Err(e) = self.exchange(op, data, limit.into()) {
            self.failed = true;
            self.kill();
            return Err(e);
        }
        Ok(&self.reply)
    }

    fn exchange(&mut self, op: u8, data: &[u8], limit: Option<Duration>) -> Result<()> {
        let end = Instant::now() + limit.unwrap_or(BLOCK_TIMEOUT);
        ensure!(data.len() <= MAX_MESSAGE, "Plugin request is too large");
        let mut head = [op, 0, 0, 0, 0];
        head[1..].copy_from_slice(&(data.len() as u32).to_ne_bytes());
        self.write(&head, end)?;
        self.write(data, end)?;
        self.read(5, limit.map(|_| end))?;
        let end = limit.map_or_else(|| Instant::now() + BLOCK_TIMEOUT, |_| end);
        let status = self.reply[0];
        let size = u32::from_ne_bytes(self.reply[1..5].try_into().unwrap()) as usize;
        ensure!(size <= MAX_MESSAGE, "Plugin reply is too large");
        self.read(size, Some(end))?;
        if status != 0 {
            bail!("{}", String::from_utf8_lossy(&self.reply));
        }
        Ok(())
    }

    fn write(&mut self, mut data: &[u8], end: Instant) -> Result<()> {
        while !data.is_empty() {
            self.socket.set_write_timeout(Some(left(end)?))?;
            match self.socket.write(data) {
                Ok(0) => return Err(self.died()),
                Ok(n) => data = &data[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Err(late()),
                Err(_) => return Err(self.died()),
            }
        }
        Ok(())
    }

    fn read(&mut self, size: usize, end: Option<Instant>) -> Result<()> {
        self.reply.resize(size, 0);
        let mut at = 0;
        while at < size {
            self.socket.set_read_timeout(end.map(left).transpose()?)?;
            match self.socket.read(&mut self.reply[at..]) {
                Ok(0) => return Err(self.died()),
                Ok(n) => at += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Err(late()),
                Err(_) => return Err(self.died()),
            }
        }
        Ok(())
    }

    fn wait(&mut self, limit: Duration) -> Option<std::process::ExitStatus> {
        let end = Instant::now() + limit;
        loop {
            match self.child.try_wait() {
                Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(2)),
                Ok(status) => return status,
                Err(_) => return None,
            }
        }
    }

    fn died(&mut self) -> anyhow::Error {
        match self.wait(Duration::from_millis(100)) {
            Some(status) => anyhow!("The plugin process crashed ({status})"),
            None => anyhow!("The plugin process closed its connection"),
        }
    }

    fn kill(&mut self) {
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // Unreaped, so the id still belongs to our child and its group.
        if let Ok(None) = self.child.try_wait() {
            unsafe { kill(-(self.child.id() as i32), 9) };
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        // End of file asks for an orderly unload; a stuck plugin is killed.
        if !self.failed {
            let _ = self.socket.shutdown(std::net::Shutdown::Both);
            let limit = Duration::from_millis(if cfg!(test) { 5000 } else { 250 });
            let status = self.wait(limit);
            // The fixtures abort when they are torn down in the wrong order.
            #[cfg(test)]
            assert!(thread::panicking() || status.is_some_and(|s| s.success()));
            #[cfg(not(test))]
            let _ = status;
        }
        self.kill();
    }
}

fn left(end: Instant) -> Result<Duration> {
    end.checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(late)
}
fn late() -> anyhow::Error {
    anyhow!("The plugin did not respond in time")
}

fn encode(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() {
                SET[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

fn decode(text: &str) -> Result<Vec<u8>> {
    ensure!(text.len().is_multiple_of(4), "Damaged plugin state");
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut have) = (0u32, 0);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => bail!("Damaged plugin state"),
        };
        bits = (bits << 6 | u32::from(v)) & 0xffffff;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    Ok(out)
}
