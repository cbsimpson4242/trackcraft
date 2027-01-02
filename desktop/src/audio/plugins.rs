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
//! Plugins run at the rate of the engine, in blocks of 1 to 256 frames, whatever
//! the audio device does: its rate is made from the finished mix. Notes,
//! controllers and automated parameters arrive on their frame. An instrument may
//! have further outputs, and any plugin another input to listen with. Buses wider
//! than stereo are folded, see `helper::fold`.
//!
//! There are two ways to run one. An export or a check opens an instance of its
//! own, waits for every block and stops with an error. Playback shares one
//! instance between the mixes that follow each other, and never waits long for
//! it; see `live.rs`. Which instances share a process is in `process.rs`.
//!
//! Notes with curves are followed while they are held, as note expressions, or
//! as channels of their own in a plugin that takes MIDI or maps it.
//!
//! System-exclusive messages go both ways, up to a size that `long.rs` names. A
//! plugin that only knows 64-bit audio gets that. MIDI 2 is not supported.
use super::{
    automation::{Dial, Line, Visit},
    modulation::{
        carried::Coming,
        run::Voiced,
        voices::guests::{Fed, Guests},
    },
    notes::Touch,
};
use crate::session::rate::Rate;
use crate::session::{control::Book, expression::Lane};
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::{fs::MetadataExt, net::UnixStream, process::CommandExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

pub(super) mod begin;
pub mod census;
#[cfg(test)]
mod census_tests;
mod clap;
#[cfg(test)]
mod clip_tests;
#[cfg(test)]
mod clock_tests;
mod editor;
#[cfg(test)]
mod guest_mix_tests;
#[cfg(test)]
mod gear_tests;
#[cfg(test)]
pub(crate) mod guest_tests;
mod helper;
mod house;
#[cfg(test)]
mod exchange_tests;
#[cfg(test)]
mod joint_tests;
#[cfg(test)]
mod latency_tests;
#[cfg(test)]
mod mixed_tests;
pub mod live;
#[cfg(test)]
mod live_tests;
pub mod long;
pub mod offers;
mod pass;
mod pool;
pub mod presets;
mod process;
pub mod rank;
mod room;
#[cfg(test)]
mod keyed_tests;
#[cfg(test)]
mod room_tests;
#[cfg(test)]
mod round_tests;
#[cfg(test)]
mod separation_tests;
#[cfg(test)]
mod sides_tests;
mod shelf;
pub mod sides;
mod spread;
mod stage;
mod state;
#[cfg(test)]
pub(crate) mod studio_tests;
#[cfg(test)]
pub(crate) mod tests;
pub mod twice;
#[cfg(test)]
mod voice_tests;
mod vst3;
#[cfg(test)]
mod wait_tests;
pub mod window;
mod wire;
pub use editor::Place;
pub use helper::News;
pub use process::{neighbours, Apart, Rules};
pub use state::{State, Store};
pub use wire::{Midi, Nudge, Opened, Output, Wanted};

/// Hidden argument that turns the executable into a plugin child process.
const HELPER: &str = "--trackcraft-plugin-helper";
const MAX_FRAMES: usize = 256;
/// Beyond what any plugin has, so that a broken one cannot exhaust the memory.
const MAX_PARAMS: usize = 1 << 16;
const MAX_STATE: usize = 1 << 30;
const MAX_MESSAGE: usize = MAX_STATE + (64 << 20);
/// Curves on the parameters of one instance.
const MAX_DIALS: usize = 4096;
const MAX_CLASSES: usize = 4096;
/// Note events in one block.
pub const MAX_NOTES: usize = 4096;
/// Movements of notes in one block.
const MAX_TOUCHES: usize = 16384;
/// Parameter changes in one block.
const MAX_CHANGES: usize = MAX_DIALS * MAX_FRAMES;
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    /// Switches the plugin off by its own means.
    #[serde(default, skip_serializing_if = "plain")]
    pub bypass: bool,
    /// What the plugin groups it under.
    #[serde(default, skip_serializing_if = "plain")]
    pub group: String,
}
fn plain<T: Default + PartialEq>(x: &T) -> bool {
    *x == T::default()
}

/// What a side-chain input listens to, before or behind its fader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tap {
    pub key: super::routing::Key,
    pub pre: bool,
    /// Ahead of the devices over there, instead of either.
    #[serde(default, skip_serializing_if = "plain")]
    pub first: bool,
}

/// The number of an instance. One that was only lent, to a plug-in whose file
/// says none, is for the running program alone: the file stays as it was.
#[derive(Clone, Copy, Debug, Default)]
struct Uid {
    n: u64,
    lent: bool,
}
impl Uid {
    fn unstored(&self) -> bool {
        self.n == 0 || self.lent
    }
}
impl PartialEq for Uid {
    fn eq(&self, other: &Self) -> bool {
        self.n == other.n || self.unstored() && other.unstored()
    }
}
impl Serialize for Uid {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_u64(self.n)
    }
}
impl<'de> Deserialize<'de> for Uid {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let n = u64::deserialize(d)?;
        Ok(Self { n, lent: false })
    }
}

/// Everything a session stores about an insert.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plugin {
    path: PathBuf,
    /// CLAP plugin id, or the VST3 class id in hexadecimal.
    id: String,
    label: String,
    #[serde(default)]
    params: Vec<Param>,
    /// The plugin's own opaque state.
    #[serde(default)]
    state: State,
    /// Makes sound from notes. Left out of effects, so their documents are unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    instrument: bool,
    /// Pages of remote controls, where they are not the usual ones.
    #[serde(default, skip_serializing_if = "Book::is_empty")]
    pub remotes: Book,
    /// Tells the instances of a project apart. Zero until it needs to be known.
    #[serde(default, skip_serializing_if = "Uid::unstored")]
    uid: Uid,
    /// What it was found to have when it last ran.
    #[serde(
        default,
        skip_serializing_if = "plain",
        serialize_with = "sides::thin"
    )]
    has: Opened,
    /// The rate that it ran at then, at which its frames are counted there.
    #[serde(default, skip_serializing_if = "plain")]
    paced: Rate,
    /// The source of its first side input, and those of all others.
    #[serde(default, skip_serializing_if = "plain")]
    pub key: Option<Tap>,
    #[serde(default, skip_serializing_if = "plain")]
    further: Vec<sides::Further>,
    /// Where its editor was, and its scale in percent, if not the screen's own.
    #[serde(default, skip_serializing_if = "plain")]
    pub window: Option<(i32, i32)>,
    #[serde(default, skip_serializing_if = "plain")]
    pub scale: Option<u16>,
    /// The size that somebody gave its editor.
    #[serde(default, skip_serializing_if = "plain")]
    pub sized: Option<(u32, u32)>,
    /// MIDI controllers it is sent, with their values at rest. 128 is channel
    /// pressure, 129 the pitch bend and 130 the program.
    #[serde(default, skip_serializing_if = "plain")]
    pub controls: Vec<(u8, u8)>,
    /// Most seconds that it may ring on behind the end of the song.
    #[serde(default, skip_serializing_if = "plain")]
    pub ring: u16,
    /// Voices that each note starts, if the plug-in can play them all. Zero is
    /// one as well.
    #[serde(default, skip_serializing_if = "plain")]
    pub stack: u8,
    /// Which of its layouts of channels is in use, if not the plugin's own first
    /// one.
    #[serde(default, skip_serializing_if = "plain")]
    pub layout: Option<u32>,
    /// It was on in the project that it came with, and is off only until its
    /// file is approved on this computer.
    #[serde(default, skip_serializing_if = "plain")]
    pub held: bool,
}
/// The most seconds that one may be late.
const LATEST: u32 = 2;
/// The usual limit for a tail, in seconds, and the longest one.
const RING: u16 = 10;
pub const MAX_RING: u16 = 60;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Class {
    id: String,
    name: String,
    #[serde(default)]
    maker: String,
}

#[derive(Serialize, Deserialize)]
struct OpenRequest {
    mark: Mark,
    id: String,
    changes: Vec<(u32, f64)>,
    /// Needs a display; the plugin is told that it may show its editor.
    editor: bool,
    /// The same, but for when it is asked to.
    live: bool,
    wanted: Wanted,
    /// The choice of channels, where there is one.
    #[serde(default)]
    layout: Option<u32>,
}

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
        let p = Self {
            path,
            id,
            label,
            params,
            state: State::new(state),
            instrument,
            ring: RING,
            ..Self::default()
        };
        ensure!(
            p.valid() && state.len() <= MAX_STATE,
            "The plugin's settings are too large or damaged"
        );
        Ok(p)
    }
    /// The file is somewhere else. What is approved there is another matter.
    pub fn relocate(&mut self, path: PathBuf) {
        self.path = path;
    }
    /// Leave out what only means something on this computer: where the file is
    /// and where its window was. `file` stands for it instead. What it listens
    /// to is for whoever takes it along.
    pub fn uproot(&mut self, file: PathBuf) {
        self.path = file;
        self.uid = Uid::default();
        (self.window, self.held) = (None, false);
    }
    /// Without its state, which is kept elsewhere.
    pub fn outline(&self) -> Self {
        Self {
            state: State::default(),
            ..self.clone()
        }
    }
    /// The settings of this outline around a state, with values as they are in
    /// `read`, which says the same in words that every program knows.
    pub fn with_state(self, read: &Self) -> Option<Self> {
        let same = |(a, b): (&Param, &Param)| a.id == b.id;
        let known = self.id == read.id
            && self.instrument == read.instrument
            && self.params.len() == read.params.len()
            && self.params.iter().zip(&read.params).all(same);
        if !known {
            return None;
        }
        let mut new = Self {
            state: read.state.clone(),
            path: read.path.clone(),
            ..self
        };
        for (p, r) in new.params.iter_mut().zip(&read.params) {
            p.value = r.value.clamp(p.min, p.max);
        }
        new.valid().then_some(new)
    }
    /// Makes nothing but notes, for an instrument behind it.
    pub fn plays_notes(&self) -> bool {
        self.instrument && self.has.sends && self.has.silent
    }
    /// What it was found to have when it last ran.
    pub fn has(&self) -> &Opened {
        &self.has
    }
    pub fn uid(&self) -> u64 {
        self.uid.n
    }
    /// Makes it an instance of its own, for a copy.
    pub fn renew(&mut self) {
        self.uid = Uid {
            n: live::fresh(),
            lent: false,
        };
    }
    /// The same where nobody has asked for anything, as when an older project
    /// is opened. Its file does not hear of it.
    pub fn lend_uid(&mut self) {
        if self.uid.unstored() {
            self.uid = Uid {
                n: live::fresh(),
                lent: true,
            };
        } else {
            self.renew();
        }
    }
    /// In frames of an engine at this rate. If it last ran at another one, that
    /// is what it can be expected to have. It is asked as soon as it runs.
    pub fn latency(&self, rate: Rate) -> u32 {
        self.paced(self.has.latency, rate)
    }
    /// How long it wants to ring on, in the same way.
    pub fn tail(&self, rate: Rate) -> u32 {
        self.paced(self.has.tail, rate)
    }
    fn paced(&self, n: u32, rate: Rate) -> u32 {
        // The largest number stands for a tail that never ends.
        if self.paced == rate || n == u32::MAX {
            return n;
        }
        let n = (f64::from(n) * rate.f64() / self.paced.f64()).round();
        n.min(f64::from(u32::MAX - 1)) as u32
    }
    /// Frames of this rate that it rings on for, as far as it may.
    pub fn rings(&self, rate: Rate) -> u64 {
        let most = u64::from(self.ring) * rate.u64();
        u64::from(self.tail(rate)).min(most)
    }
    pub fn state(&self) -> &State {
        &self.state
    }
    pub(crate) fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }
    pub fn valid(&self) -> bool {
        let known = |p: &Param| {
            let finite = [p.min, p.max, p.base, p.value]
                .iter()
                .all(|x| x.is_finite());
            finite && p.min <= p.value && p.value <= p.max && p.min <= p.base && p.base <= p.max
        };
        self.params.len() <= MAX_PARAMS
            && self.params.iter().all(known)
            && self.remotes.valid()
            && self.valid_sides()
            && self.has.latency <= LATEST * Rate::ALL[5].hz()
            && self.scale.is_none_or(|s| (50..=800).contains(&s))
            && self.ring <= MAX_RING
            && self.stack as usize <= super::instruments::MAX_STACK
            && self.controls.len() <= 131
            && self.controls.iter().enumerate().all(|(i, c)| {
                c.0 < 131 && c.1 < 128 && self.controls[..i].iter().all(|x| x.0 != c.0)
            })
    }
    /// Whether an instance that runs as `old` only needs other settings to run
    /// as this one.
    pub fn alike(&self, old: &Self) -> bool {
        (
            self.uid(),
            &self.path,
            &self.id,
            self.instrument,
            self.key,
            &self.further,
            self.side_bits(),
            &self.controls,
        ) == (
            old.uid(),
            &old.path,
            &old.id,
            old.instrument,
            old.key,
            &old.further,
            old.side_bits(),
            &old.controls,
        ) && (self.has.latency, self.paced) == (old.has.latency, old.paced)
    }
    /// Takes over the parameters as the plugin lists them now. The curves on
    /// them stay where they are, by the plugin's own numbers.
    pub fn learn(&mut self, params: Vec<Param>) {
        self.params = params;
    }
    /// Takes over what an instance has saved.
    pub fn absorb(&mut self, params: Vec<Param>, state: State) {
        (self.params, self.state) = (params, state);
    }
    /// The same plugin is in this file here. The settings stay, and what it is
    /// now known to have comes along.
    pub fn found(&mut self, here: &Self) {
        (self.path, self.label) = (here.path.clone(), here.label.clone());
        (self.has, self.instrument) = (here.has.clone(), here.instrument);
        let old = std::mem::replace(&mut self.params, here.params.clone());
        for p in &mut self.params {
            if let Some(o) = old.iter().find(|o| o.id == p.id) {
                p.base = o.base.clamp(p.min, p.max);
                p.value = o.value.clamp(p.min, p.max);
            }
        }
        self.held = false;
    }
    /// Notes it can play at once as it is set, and voices for each of them.
    /// None if it cannot play one key several times.
    pub fn room(&self) -> Option<(usize, usize)> {
        let voices = self.has.voices as usize;
        let stack = (self.stack.max(1) as usize).min(voices);
        (voices > 0).then(|| (voices / stack, stack))
    }
    #[cfg(test)]
    pub fn note(&mut self, has: Opened) {
        self.note_at(has, Rate::FILE);
    }
    /// What it told while it ran at this rate.
    pub fn note_at(&mut self, has: Opened, rate: Rate) {
        (self.has, self.paced) = (has, rate);
        self.refind_sides();
    }
    /// The parameter that switches the plugin off, if it has one.
    pub fn own_bypass(&self) -> Option<&Param> {
        self.params.iter().find(|p| p.bypass)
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
    #[cfg(test)]
    pub fn approve(path: &Path) -> Result<Plugin> {
        Self::inspect(path, None, true)?
            .into_iter()
            .next()
            .context("No effect or instrument found")
    }

    /// As [`Self::approve`], returning every usable plugin in the file.
    pub fn approve_all(path: &Path) -> Result<Vec<Plugin>> {
        Self::inspect(path, None, false)
    }

    /// As [`Self::approve`], for the one plugin of the file with this id.
    pub fn approve_one(path: &Path, id: &str) -> Result<Vec<Plugin>> {
        Self::inspect(path, Some(id), true)
    }

    /// Approves the plugin named by a received session and keeps the session's
    /// state and parameters. Requires the same explicit user action.
    #[cfg(test)]
    pub fn approve_existing(&self) -> Result<()> {
        let path = fs::canonicalize(&self.path)?;
        ensure!(path == self.path, "The plugin path is not canonical");
        Self::inspect(&path, Some(&self.id), true).map(drop)
    }

    #[cfg(test)]
    pub fn revoke(&self) -> Result<()> {
        update_approvals(|list| list.retain(|m| m.path != self.path))
    }

    /// Runs an approved plugin briefly to fold parameter changes into its state.
    /// Optional: `set` alone already persists.
    #[cfg(test)]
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
    #[cfg(test)]
    pub fn edit(&self) -> Result<Plugin> {
        let mut host = Host::launch(self, true)?;
        host.show(&self.label)
            .with_context(|| format!("Cannot show the editor of {}", self.label))?;
        host.link().request(helper::RUN, &[], None)?;
        host.link().request(helper::DETACH, &[], OPEN_TIMEOUT)?;
        // The first block delivers the last edits to the sound. The second gives the
        // plugin the main thread, should it have asked for it.
        for _ in 0..2 {
            host.process(&mut [0.; 2 * MAX_FRAMES])?;
        }
        host.snapshot(self.path.clone(), self.id.clone(), self.label.clone())
            .map(|p| self.lend(p))
    }

    /// Everything around the settings for another state of it.
    #[cfg(test)]
    fn lend(&self, p: Plugin) -> Plugin {
        Plugin {
            params: p.params,
            state: p.state,
            has: p.has,
            paced: p.paced,
            ..self.clone()
        }
    }

    fn inspect(path: &Path, only: Option<&str>, first: bool) -> Result<Vec<Plugin>> {
        let path = fs::canonicalize(path).context("Plugin not found")?;
        ensure!(path.to_str().is_some(), "The plugin path is not UTF-8");
        let mark = Mark::of(&path)?;
        let classes = shelf::scan(&mark)?;
        let mut found = vec![];
        let mut problem = anyhow!("No matching plugin found");
        for class in classes {
            if only.is_some_and(|id| id != class.id) {
                continue;
            }
            let test = || -> Result<Plugin> {
                let mut host = Host::start(
                    Link::spawn(None)?,
                    &OpenRequest {
                        mark: mark.clone(),
                        id: class.id.clone(),
                        changes: vec![],
                        editor: false,
                        live: false,
                        wanted: Wanted::default(),
                        layout: None,
                    },
                    &[],
                )?;
                host.process(&mut [0.; 2 * MAX_FRAMES])?;
                host.snapshot(path.clone(), class.id.clone(), class.name.clone())
            };
            match test() {
                Ok(p) => {
                    found.push(Plugin { ring: RING, ..p });
                    if first {
                        break;
                    }
                }
                Err(e) => problem = e.context(class.name),
            }
        }
        if found.is_empty() {
            return Err(problem.context("The file has no usable effect or instrument"));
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

/// What a plugin or its helper said about why something cannot be. It was well
/// enough to say so, unlike one that crashed or never answered.
#[derive(Debug)]
struct Refusal(String);
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Refusal {}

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

/// Whether the user approved this very file before.
pub fn trusted(path: &Path) -> bool {
    let mark = fs::canonicalize(path).map(|p| Mark::of(&p));
    matches!((mark, approvals()), (Ok(Ok(mark)), Ok(all)) if all.contains(&mark))
}

/// The files that were approved on this computer. They may have changed since.
pub fn approved_files() -> Result<Vec<PathBuf>> {
    Ok(approvals()?.into_iter().map(|m| m.path).collect())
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

/// Installed plugin paths in a stable order, also from the folders that the user
/// has added. Only reads directories.
pub fn candidates() -> Result<Vec<PathBuf>> {
    let mut roots = usual_folders();
    roots.extend(census::Census::load().folders);
    Ok(find(&roots))
}
/// Where plugins of either format are put on this system.
fn usual_folders() -> Vec<PathBuf> {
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
    roots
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
/// The folder of every thread, where the whole program runs as a test.
#[cfg(test)]
static EVERYWHERE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
#[cfg(test)]
pub(crate) fn use_config_everywhere(dir: PathBuf) {
    EVERYWHERE.set(dir).unwrap();
}
/// Takes that folder along to a thread that the test starts.
#[cfg(test)]
pub(crate) fn same_config() -> impl FnOnce() + Send {
    let dir = CONFIG.with(|c| c.borrow().clone());
    move || CONFIG.with(|c| *c.borrow_mut() = dir)
}
/// Work for another thread, which finds the same settings as this one. That
/// only makes a difference in a test.
pub fn carried<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    #[cfg(test)]
    let dir = config().ok();
    move || {
        #[cfg(test)]
        if let Some(dir) = dir {
            use_config(&dir);
        }
        work()
    }
}
#[cfg(test)]
fn config() -> Result<PathBuf> {
    CONFIG
        .with(|c| c.borrow().clone())
        .or_else(|| EVERYWHERE.get().cloned())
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

/// What a block brings to a plugin besides its input and notes.
#[derive(Clone, Copy, Default)]
pub struct Feed<'a> {
    pub midi: &'a [Midi],
    /// Exclusive messages, if there are any.
    pub long: Option<&'a long::Long>,
    pub sides: sides::Sides<'a>,
    /// Performance frame of the block, and how fast its keys will come up, for
    /// an instrument.
    pub now: i64,
    pub lifts: &'a [(u16, u8, u8)],
    /// Curves that those keys bring along for its parameters.
    pub brings: &'a [Coming],
}

/// A plugin at one place of one mix. It has a process of its own, or takes
/// turns on a shared one that plays; see `live.rs`.
pub struct Host {
    link: Option<Link>,
    live: Option<live::Lease>,
    rate: Rate,
    latency: u32,
    instrument: bool,
    has: Opened,
    message: Vec<u8>,
    /// Timeline frame of the next block.
    frame: u64,
    dials: Vec<Dial>,
    outs: usize,
    /// What goes along with the next block.
    place: Option<[u8; 63]>,
    transport: Option<wire::Transport>,
    sets: Vec<(u32, f64)>,
    /// What came with the last one.
    back: wire::Received,
    /// The input as late as the plugin's sound, for blocks that it misses.
    dry: super::sound::Wait,
    missed: bool,
    /// Nothing has been played on this instance yet.
    fresh: bool,
    params: Vec<Param>,
    stack: u8,
    /// Its notes, where each has a number.
    guests: Option<Box<Guests>>,
}

impl Host {
    /// Starts an approved plugin with its saved state and parameters.
    #[cfg(test)]
    pub fn open(plugin: &Plugin) -> Result<Self> {
        Self::launch(plugin, false)
    }
    /// For a mix. One that plays shares its instances with the mix before it
    /// and goes on without those that fail; any other has its own.
    pub(super) fn for_mix(plugin: &Plugin, outs: usize, rate: Rate) -> Result<Self> {
        let wanted = Wanted {
            sides: plugin.side_bits(),
            outs: outs.min(plugin.has.outs.len()) as u8,
            offline: false,
            rate,
        };
        if let Some(lease) = live::lease(plugin, wanted) {
            let has = lease.has(plugin);
            let fresh = lease.fresh;
            return Ok(Self {
                fresh,
                params: plugin.params.clone(),
                ..Self::with(None, Some(lease), has, wanted)
            });
        }
        let offline = Wanted {
            offline: true,
            ..wanted
        };
        Ok(Self {
            params: plugin.params.clone(),
            ..Self::run(&begin::opened(plugin), false, offline)?
        })
    }
    /// Whether its first block starts from silence, rather than going on from
    /// the mix before.
    pub(super) fn fresh(&self) -> bool {
        self.fresh
    }
    pub(super) fn has(&self) -> &Opened {
        &self.has
    }

    #[cfg(test)]
    fn launch(plugin: &Plugin, editor: bool) -> Result<Self> {
        Self::run(plugin, editor, Wanted::default())
    }
    fn run(plugin: &Plugin, editor: bool, wanted: Wanted) -> Result<Self> {
        let request = plugin.request(editor, false, wanted)?;
        // A mix keeps to the processes that plugins are to share.
        let link = if wanted.offline {
            Link::place(plugin, true)?.0
        } else {
            Link::spawn(None)?
        };
        let host = Self::start(link, &request, plugin.state.bytes()?)
            .with_context(|| format!("Cannot open {}", plugin.label))?;
        ensure!(
            host.instrument || !plugin.instrument,
            "{} is not an instrument",
            plugin.label
        );
        Ok(host)
    }

    fn start(mut link: Link, request: &OpenRequest, state: &[u8]) -> Result<Self> {
        let has = link.open(request, state)?;
        Ok(Self::with(Some(link), None, has, request.wanted))
    }
    fn with(link: Option<Link>, live: Option<live::Lease>, has: Opened, wanted: Wanted) -> Self {
        let latency = has.latency;
        let late = if live.is_some() { latency as usize } else { 0 };
        Self {
            link,
            live,
            rate: wanted.rate,
            latency,
            instrument: has.instrument,
            has,
            message: Vec::with_capacity(
                MAX_FRAMES * (24 + 8 * wanted.sides.count_ones() as usize)
                    + 4096
                    + long::ROOM
                    + long::MOST * 6,
            ),
            frame: 0,
            dials: vec![],
            outs: wanted.outs.into(),
            place: None,
            transport: None,
            sets: Vec::with_capacity(64),
            back: wire::Received {
                outs: Vec::with_capacity(wanted.outs as usize * MAX_FRAMES * 2),
                heard: Vec::with_capacity(2048),
                ..Default::default()
            },
            dry: super::sound::Wait::new(late),
            missed: false,
            fresh: true,
            params: vec![],
            stack: 1,
            guests: None,
        }
    }
    /// The connection of a process of its own.
    fn link(&mut self) -> &mut Link {
        self.link.as_mut().expect("a process of its own")
    }

    /// Put curves on the plugin's parameters. They follow the position given
    /// by [`Self::timing`] or [`Self::locate`].
    pub(super) fn bind(&mut self, lines: impl IntoIterator<Item = Line>, plugin: &Plugin) {
        self.params.clone_from(&plugin.params);
        self.stack = plugin.stack;
        self.guests = Guests::new(None, &self.has, &self.params, self.stack, self.rate);
        self.numbered();
        lines.into_iter().for_each(|l| self.bind_line(l));
    }
    /// Let modulators move parameters for single notes, where the plug-in
    /// allows that. Takes nothing from the heap if they are the same ones.
    pub(super) fn guide(&mut self, voiced: Option<Voiced>) {
        let same = match &self.guests {
            Some(g) => g.serves(&voiced),
            None => voiced.as_ref().is_none_or(|v| !v.0.hosts()),
        };
        if !same {
            self.guests = Guests::new(voiced, &self.has, &self.params, self.stack, self.rate);
            self.numbered();
        }
    }
    fn numbered(&mut self) {
        self.back.numbered = self.guests.is_some();
        if self.guests.is_some() {
            self.message.reserve(1 << 16);
            self.back.ended.reserve(1024);
        }
    }
    pub(super) fn bind_line(&mut self, line: Line) {
        if let Some(dial) = Dial::new(line, &self.params).filter(|_| self.dials.len() < MAX_DIALS) {
            self.dials.push(dial);
            self.message.reserve(MAX_FRAMES);
        }
    }
    pub(super) fn visit(&mut self, f: Visit) {
        self.dials.iter_mut().for_each(|d| f(d.line()));
    }

    #[cfg(test)]
    fn show(&mut self, title: &str) -> Result<()> {
        self.link()
            .request(helper::EDIT, title.as_bytes(), OPEN_TIMEOUT)
            .map(drop)
    }

    /// Delay in frames when this host was made. The mix makes up for it.
    pub fn latency(&self) -> u32 {
        self.latency
    }
    /// The plugin had nothing for the last block, and the track went on without.
    pub fn lost(&self) -> bool {
        self.missed
    }
    /// How many further outputs come back.
    pub fn outs(&self) -> usize {
        self.outs
    }
    /// Notes and controllers that the plugin sent in the last block.
    pub fn heard(&self) -> &[Midi] {
        &self.back.heard
    }
    /// Exclusive messages that it sent in the last block.
    pub fn said(&self) -> &long::Long {
        &self.back.said
    }
    /// Its first further outputs in the last block, stereo one after another.
    pub fn further(&self) -> &[f32] {
        &self.back.outs
    }
    /// Tells where the song repeats and whether it plays, from the next block on.
    pub fn transport(&mut self, playing: bool, cycle: Option<((f64, f64), (f64, f64))>) {
        self.transport = Some((playing, false, cycle));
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
        self.process_fed(pcm, events, touches, Feed::default())
    }

    /// The same with everything else that a plugin can hear.
    pub fn process_fed(
        &mut self,
        pcm: &mut [f32],
        events: &[(u16, u8, u8)],
        touches: &[Touch],
        feed: Feed<'_>,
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
        ensure!(
            feed.sides.fits(pcm.len()),
            "The side-chain must be as long as the block"
        );
        if let Some(lease) = &self.live {
            if lease.wishes(&mut self.sets) {
                // Curves come first, also over a value that was set by hand.
                self.dials.iter_mut().for_each(Dial::renew);
            }
        }
        // In time order. Which key was struck first is not for us to say.
        let mut sorted = vec![];
        let events = if events.is_sorted_by_key(|e| e.0) {
            events
        } else {
            sorted.extend_from_slice(events);
            sorted.sort_by_key(|e| e.0);
            &sorted
        };
        if let Some(g) = &mut self.guests {
            if self.place.is_some_and(|p| p[41] != 0) {
                g.reset();
            }
            self.sets.iter().for_each(|&(id, v)| g.turned(0, id, v));
        }
        // Layout: whatever goes along, and the operation it is for. Then, with
        // curves, the number of parameter changes and each one's frame, id and
        // value in time order. Then the number of events, the events in time
        // order, and interleaved audio.
        let message = &mut self.message;
        message.clear();
        // Exclusive messages come first of all.
        match feed.long {
            Some(long) => long.write(message),
            None => message.extend([0; 8]),
        }
        message.push(helper::ALSO);
        let frames = pcm.len() / 2;
        let also = wire::Also {
            locate: self.place.as_ref().map(|p| &p[..]),
            transport: self.transport.take(),
            outs: self.outs,
        };
        also.write(message, &self.sets, feed.midi, feed.sides);
        self.sets.clear();
        self.place = None;
        // Whatever moves goes ahead of the operation it is meant for.
        let touches = &touches[..touches.len().min(MAX_TOUCHES)];
        let inner = if self.dials.is_empty() {
            helper::PROCESS
        } else {
            helper::AUTOMATE
        };
        let ahead = message.len();
        if !touches.is_empty() && self.instrument {
            message.push(helper::EXPRESS);
            message.extend((touches.len() as u32).to_ne_bytes());
            for t in touches {
                message.extend(t.at.to_ne_bytes());
                message.extend([t.key, t.lane as u8]);
                message.extend(t.value.to_ne_bytes());
            }
        }
        message.push(inner);
        if !self.dials.is_empty() {
            let head = message.len();
            message.extend([0; 4]);
            let mut count = 0u32;
            for at in 0..frames {
                for d in &mut self.dials {
                    if let Some(value) = d.change(self.frame + at as u64, at + 1 == frames) {
                        message.extend((at as u16).to_ne_bytes());
                        message.extend(d.id.to_ne_bytes());
                        message.extend(value.to_ne_bytes());
                        count += 1;
                        if let Some(g) = &mut self.guests {
                            g.turned(at as u16, d.id, value);
                        }
                    }
                }
            }
            message[head..head + 4].copy_from_slice(&count.to_ne_bytes());
        }
        self.frame += frames as u64;
        let mut events = events;
        if let Some(g) = &mut self.guests {
            g.run(&Fed {
                events,
                touches,
                midi: feed.midi,
                lifts: feed.lifts,
                brings: feed.brings,
                now: feed.now,
                frames,
            });
            events = &g.events;
            // Ahead of the operation, and of what held notes do.
            let end = message.len();
            message.push(helper::VOICED);
            wire::put_nudges(message, &g.ids, &g.nudges);
            let size = message.len() - end;
            message[ahead..].rotate_right(size);
        }
        message.extend((events.len() as u32).to_ne_bytes());
        for &(at, key, velocity) in events {
            message.extend(at.to_ne_bytes());
            message.extend([key, velocity]);
        }
        message.extend(pcm.iter().flat_map(|x| x.to_ne_bytes()));
        match (&mut self.link, &self.live) {
            (Some(link), _) => {
                let reply = link.request(helper::MORE, &self.message, BLOCK_TIMEOUT)?;
                self.back.read_more(reply, self.outs, pcm)?;
                if let Some(g) = &mut self.guests {
                    g.ended(&self.back.ended);
                }
                Ok(())
            }
            (_, Some(lease)) => {
                let mut late = [0.; 2 * MAX_FRAMES];
                let late = &mut late[..pcm.len()];
                late.copy_from_slice(pcm);
                self.dry.run(late);
                let done = lease.block(&self.message, self.outs, pcm, &mut self.back);
                if let Some(g) = self.guests.as_mut().filter(|_| done) {
                    g.ended(&self.back.ended);
                }
                if !done {
                    // The track goes on without it: an effect lets its input
                    // through, and an instrument is silent.
                    if self.instrument {
                        pcm.fill(0.);
                    } else {
                        pcm.copy_from_slice(late);
                    }
                    self.back.heard.clear();
                    self.back.said.clear();
                    self.back.outs.clear();
                    self.back.outs.resize(pcm.len() * self.outs, 0.);
                }
                if std::mem::replace(&mut self.missed, !done) && done {
                    self.dials.iter_mut().for_each(Dial::renew);
                }
                Ok(())
            }
            _ => bail!("The plugin is not open"),
        }
    }

    /// Changes a parameter from the start of the next block.
    #[cfg(test)]
    pub fn set(&mut self, id: u32, value: f64) -> Result<()> {
        ensure!(value.is_finite(), "Plugin parameters must be finite");
        self.sets.push((id, value));
        Ok(())
    }

    /// Clears delay lines, releases every key and sets the musical position. Use at start, after a
    /// seek and when a loop wraps; later blocks advance the position.
    #[cfg(test)]
    pub fn locate(&mut self, frame: u64, bpm: f64) -> Result<()> {
        ensure!(bpm.is_finite() && bpm > 0., "Invalid plugin tempo");
        self.frame = frame;
        self.dials.iter_mut().for_each(Dial::renew);
        let bpm = bpm.into();
        let section = crate::session::Section {
            bpm,
            to: bpm,
            ..crate::session::Section::begin(self.rate)
        };
        self.stand(frame, section, true);
        Ok(())
    }
    /// Whether both are the same running instance. One that failed and was
    /// started anew is another one.
    pub(super) fn same(&self, old: &Self) -> bool {
        match (&self.live, &old.live) {
            (Some(a), Some(b)) => a.same(b),
            _ => false,
        }
    }
    /// Go on right where another mix has left the same instance. False if that
    /// is another one, which begins anew.
    pub(super) fn go_on(&mut self, old: &mut Self) -> bool {
        if !self.same(old) || self.latency != old.latency {
            return false;
        }
        (self.frame, self.missed) = (old.frame, old.missed);
        self.fresh &= old.fresh;
        if self.dry.frames() == old.dry.frames() {
            std::mem::swap(&mut self.dry, &mut old.dry);
        }
        if self.guests.is_some() == old.guests.is_some() {
            std::mem::swap(&mut self.guests, &mut old.guests);
        }
        true
    }
    /// Notes the position for the next block. A reset that is still to come
    /// does not get lost.
    fn stand(&mut self, at: u64, s: crate::session::Section, reset: bool) {
        let reset = reset || self.place.is_some_and(|p| p[41] != 0);
        // Bars are counted from the last change of meter.
        let zero = s.beats - s.lead;
        let rise = s.speed(at as f64 + 1.) - s.speed(at as f64);
        let s = s.here(at);
        let mut data = [0; 63];
        data[..8].copy_from_slice(&at.to_ne_bytes());
        data[8..16].copy_from_slice(&s.bpm.f64().to_ne_bytes());
        data[16..24].copy_from_slice(&s.frame.min(at).to_ne_bytes());
        data[24..32].copy_from_slice(&s.beats.to_ne_bytes());
        data[32..40].copy_from_slice(&s.bar.saturating_sub(1).to_ne_bytes());
        (data[40], data[41]) = (s.meter, reset.into());
        data[42] = s.under;
        data[43..51].copy_from_slice(&zero.to_ne_bytes());
        data[51..59].copy_from_slice(&rise.to_ne_bytes());
        data[59..].copy_from_slice(&s.rate.hz().to_ne_bytes());
        self.place = Some(data);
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
        self.stand(at, s, reset);
        Ok(())
    }
    fn snapshot(&mut self, path: PathBuf, id: String, label: String) -> Result<Plugin> {
        let has = self.has.clone();
        let sets = std::mem::take(&mut self.sets);
        let link = self.link();
        for (id, value) in sets {
            let mut data = id.to_ne_bytes().to_vec();
            data.extend(value.to_ne_bytes());
            link.request(helper::SET, &data, BLOCK_TIMEOUT)?;
        }
        let reply = link.request(helper::SNAPSHOT, &[], OPEN_TIMEOUT)?;
        let (params, state): (Vec<Param>, _) = wire::read_state(reply)?;
        Ok(Plugin {
            path,
            id,
            label,
            params,
            state: State::new(state),
            instrument: has.instrument,
            has,
            ..Plugin::default()
        })
    }
}
impl Plugin {
    fn request(&self, editor: bool, live: bool, wanted: Wanted) -> Result<OpenRequest> {
        let mark = self.check()?;
        ensure!(
            self.params.len() <= MAX_PARAMS,
            "The saved plugin settings are too large"
        );
        Ok(OpenRequest {
            mark,
            id: self.id.clone(),
            changes: self.moved(),
            editor,
            live,
            wanted,
            layout: self.layout,
        })
    }
    /// Parameters that differ from the saved state.
    fn moved(&self) -> Vec<(u32, f64)> {
        let moved = self.params.iter().filter(|p| p.value != p.base);
        moved.map(|p| (p.id, p.value)).collect()
    }
}

/// Parent side of the connection to one plugin. The first failure ends its
/// process, or only the plugin where others are in the same one.
struct Link {
    /// Shared with whoever may have to end it from another thread.
    process: Arc<process::Process>,
    /// Which guest of a shared process this is, or zero.
    who: u64,
    socket: UnixStream,
    /// The reply as far as it has arrived, behind its head.
    reply: Vec<u8>,
    have: usize,
    failed: bool,
    /// The plugin said itself what went wrong, so its process goes on.
    told: bool,
}
fn locked<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// The connection to a process that crashes stays open for as long as the
/// system collects what is left of it, which can be seconds: longer than the
/// mix waits, so that a crash looked like a plug-in that hangs. A limit of one
/// byte is how the kernel is told not to start its collector.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn uncollected() {
    #[repr(C)]
    struct Limit {
        soft: u64,
        hard: u64,
    }
    extern "C" {
        fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
        fn setrlimit(resource: i32, limit: *const Limit) -> i32;
    }
    const CORE: i32 = 4;
    let mut limit = Limit { soft: 0, hard: 0 };
    // SAFETY: both calls take a pointer to a live value of the C layout.
    unsafe {
        if getrlimit(CORE, &mut limit) == 0 && limit.hard > 0 {
            limit.soft = 1;
            setrlimit(CORE, &limit);
        }
    }
}
impl Link {
    /// `second` is another connection that the child is to have.
    fn spawn(second: Option<&UnixStream>) -> Result<Self> {
        let (child, socket) = Self::start(second)?;
        Ok(Self::with(process::Process::own(child), 0, socket))
    }
    fn start(second: Option<&UnixStream>) -> Result<(Child, UnixStream)> {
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
            command.env_remove("WAYLAND_DISPLAY");
            match DISPLAY.with(|d| d.borrow().clone()) {
                Some(name) if name.starts_with("wayland") => {
                    command.env("WAYLAND_DISPLAY", name).env_remove("DISPLAY")
                }
                Some(display) => command.env("DISPLAY", display),
                None => command.env_remove("DISPLAY"),
            };
        }
        if let Some(second) = second {
            extern "C" {
                fn fcntl(fd: i32, command: i32, ...) -> i32;
            }
            const SET_FLAGS: i32 = 2;
            let fd = second.as_raw_fd();
            command.env(helper::SECOND, fd.to_string());
            // Closed in every other child, so only this one holds it.
            unsafe {
                command.pre_exec(move || match fcntl(fd, SET_FLAGS, 0) {
                    -1 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                });
            }
        }
        // Safety: only makes two system calls between fork and exec.
        #[cfg(all(target_os = "linux", target_pointer_width = "64"))]
        unsafe {
            command.pre_exec(|| {
                uncollected();
                Ok(())
            });
        }
        // A plugin's console output cannot reach the protocol on descriptor 0.
        let child = command
            .stdin(Stdio::from(OwnedFd::from(other)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("Cannot start the plugin process")?;
        Ok((child, socket))
    }
    fn with(process: Arc<process::Process>, who: u64, socket: UnixStream) -> Self {
        Self {
            process,
            who,
            socket,
            // Room for a block with all its outputs and notes.
            reply: Vec::with_capacity(1 << 17),
            have: 0,
            failed: false,
            told: false,
        }
    }
    /// A place in the process that the plugin shares with others, or in one of
    /// its own, and the second connection to it.
    fn place(plugin: &Plugin, offline: bool) -> Result<(Self, UnixStream)> {
        let Some(process) = process::Process::of(plugin, offline)? else {
            let (second, other) = UnixStream::pair()?;
            return Ok((Self::spawn(Some(&other))?, second));
        };
        let (who, [socket, second]) = process.enter(plugin.uid(), &plugin.label)?;
        Ok((Self::with(process, who, socket), second))
    }
    fn open(&mut self, request: &OpenRequest, state: &[u8]) -> Result<Opened> {
        let data = wire::with_state(request, state)?;
        // Its main thread opens one at a time, and each has all the time.
        let process = self.process.clone();
        let _turn = process.opening();
        let reply = self.request(helper::OPEN, &data, OPEN_TIMEOUT)?;
        Ok(serde_json::from_slice(reply)?)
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
        self.ask(op, data, limit.unwrap_or(BLOCK_TIMEOUT))?;
        ensure!(self.answer(limit)?, late());
        self.finish()
    }
    /// Sends a request. The limit is for each piece of a long one.
    fn ask(&mut self, op: u8, data: &[u8], limit: Duration) -> Result<()> {
        ensure!(data.len() <= MAX_MESSAGE, "Plugin request is too large");
        let mut head = [op, 0, 0, 0, 0];
        head[1..].copy_from_slice(&(data.len() as u32).to_ne_bytes());
        self.write(&head, limit)?;
        self.write(data, limit)
    }
    /// Goes on reading a reply until it is complete, for so long without any
    /// progress. False if there is more to come.
    fn answer(&mut self, limit: Option<Duration>) -> Result<bool> {
        loop {
            let size = match self.reply.get(1..5).filter(|_| self.have >= 5) {
                Some(size) => 5 + u32::from_ne_bytes(size.try_into().unwrap()) as usize,
                None => 5,
            };
            ensure!(size <= MAX_MESSAGE + 5, "Plugin reply is too large");
            if self.have >= 5 && self.have == size {
                return Ok(true);
            }
            // Large ones grow as they arrive, whatever their head claims.
            let room = size.min(self.have + (1 << 20));
            if self.reply.len() < room {
                self.reply.resize(room, 0);
            }
            self.socket.set_read_timeout(limit)?;
            match self.socket.read(&mut self.reply[self.have..room]) {
                Ok(0) => return Err(self.died()),
                Ok(n) => self.have += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(false),
                Err(_) => return Err(self.died()),
            }
        }
    }
    /// The same with what has arrived already. Even the shortest limit would let
    /// the mix sleep until the next tick of the system's clock.
    fn look(&mut self) -> Result<bool> {
        self.socket.set_nonblocking(true)?;
        let done = self.answer(None);
        self.socket.set_nonblocking(false)?;
        done
    }
    /// Takes the head off a complete reply.
    fn finish(&mut self) -> Result<()> {
        let status = self.reply[0];
        let size = std::mem::take(&mut self.have) - 5;
        self.reply.copy_within(5..5 + size, 0);
        self.reply.truncate(size);
        if status != 0 {
            self.told = true;
            return Err(Refusal(String::from_utf8_lossy(&self.reply).into()).into());
        }
        Ok(())
    }

    fn write(&mut self, mut data: &[u8], limit: Duration) -> Result<()> {
        self.socket.set_write_timeout(Some(limit))?;
        while !data.is_empty() {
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

    fn died(&mut self) -> anyhow::Error {
        let limit = Duration::from_millis(100);
        anyhow!("{}", self.process.explain(self.who, limit))
    }

    /// Ends the process, unless it still serves others well.
    fn kill(&mut self) {
        if self.told && self.process.is_shared() {
            let _ = self.socket.shutdown(std::net::Shutdown::Both);
        } else {
            self.process.end(self.who);
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        if self.process.is_shared() {
            // End of file asks for an orderly unload. The process stays.
            let _ = self.socket.shutdown(std::net::Shutdown::Both);
            self.process.leave(self.who);
            return;
        }
        // End of file asks for an orderly unload; a stuck plugin is killed.
        if !self.failed {
            let _ = self.socket.shutdown(std::net::Shutdown::Both);
            let limit = Duration::from_millis(if cfg!(test) { 5000 } else { 250 });
            let status = self.process.wait(limit);
            // The fixtures abort when they are torn down in the wrong order.
            #[cfg(test)]
            assert!(thread::panicking() || status.is_some_and(|s| s.success()));
            #[cfg(not(test))]
            let _ = status;
        }
        self.process.end(self.who);
    }
}

fn end(child: &mut Child) {
    extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    // Unreaped, so the id still belongs to our child and its group.
    if let Ok(None) = child.try_wait() {
        unsafe { kill(-(child.id() as i32), 9) };
        let _ = child.kill();
        let _ = child.wait();
    }
}
fn late() -> anyhow::Error {
    anyhow!("The plugin did not respond in time")
}
