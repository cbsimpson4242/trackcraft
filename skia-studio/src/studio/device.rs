// SPDX-License-Identifier: GPL-3.0-or-later
//! The device page of the Sound tools, and what the Devices tab knows about
//! the modules it shows. Curves are worked out when a module changes, levels
//! and spectra whenever its tap has something new.
use super::{hosted::Feed, *};
use crate::audio::sound::{
    catalog, contour, eq, impulse, midi_out,
    picture::{self, Handle, Picture},
    pitch, presets,
    tap::{Tap, LEVELS},
    view, Spec, Unit, OUTLET,
};
use crate::audio::{automation as auto, modulation::Modulators, routing::Key as Source};
use envelope::Hold;
use session::Rate;
use session::listening::Who;
use std::sync::Arc;

#[path = "device/pool.rs"]
pub mod pool;
#[path = "device/fingers.rs"]
mod fingers;
pub(in crate::studio) use fingers::Point;
#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;

/// Parts of the page and of the Devices tab that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The graph, and a point in it that can be dragged.
    Plot,
    Handle(usize),
    /// Open a module on the page, or switch it, by its place in the sound.
    Open(usize),
    Power(usize),
    /// Move the row of devices.
    Scroll(i32),
    Row,
}
/// Keys of the page. Numbers are directions, and the switch makes fine steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Choose the next point of the graph.
    Point(i32),
    Across(i32, bool),
    Up(i32, bool),
    /// The width of a point, where it has one.
    Wide(i32, bool),
    /// Switch on a free band of the equalizer.
    Add,
    /// Move the row of devices on the Devices tab.
    Row(i32),
}

/// Controls before the parameters, in cards of four.
pub const FIXED: usize = 16;
pub const GROUP: &str = "Settings";
/// The first of two controls that receivers have in the place of chains.
const TAKES: usize = 6;
/// The one for what a device reads, or for what is heard of its key.
const LAST: usize = 11;
/// What was asked of which player, and in which chain.
type Sent = (usize, Way, Vec<(u16, *const Tap)>);
/// Points in a curve.
const POINTS: usize = 241;
/// Most modules measured at once.
const WATCHED: usize = 8;

/// A module on screen.
pub struct Shown {
    /// Its place in the sound, in reading order, and how deep it is nested.
    pub index: usize,
    pub module: Module,
    pub picture: Picture,
    pub handles: Vec<Handle>,
    pub about: String,
    /// What its connectors need, and whether something is wrong with them.
    pub note: Option<(String, bool)>,
    pub preset: Option<usize>,
    pub levels: [f32; LEVELS],
    pub spectrum: Option<view::Spectrum>,
    /// The latest frames, for the views that draw them, once there are any.
    pub frames: Vec<[f32; 4]>,
    pub fresh: bool,
    /// What a tuner hears.
    pub tuning: Option<Box<pitch::Reading>>,
    pub correlation: f32,
    /// Peaks before and after, falling slowly.
    pub peaks: [f32; 2],
    bpm: Bpm,
    tap: Arc<Tap>,
    seen: u64,
}
impl Viewer {
    /// What is listened to for the pictures on show.
    fn heard(&self) -> impl Iterator<Item = (Place, Way, u16, Arc<Tap>)> + '_ {
        let place = self.place;
        let all = self.shown.iter();
        let all =
            all.filter_map(move |s| place.map(|(p, way)| (p, way, s.module.id, s.tap.clone())));
        let other = self.other.as_ref().filter(|_| self.compares());
        all.chain(other.map(|o| (o.place, Way::default(), OUTLET, o.tap.clone())))
    }
    /// Forget pictures and taps. They are made again when they are looked at.
    pub fn rest(&mut self) {
        self.shown = vec![];
        self.sent = None;
        self.grab = None;
        self.wanted = None;
        self.other = None;
    }
}
impl Shown {
    fn new(index: usize, module: Module, (bpm, rate): (Bpm, Rate)) -> Self {
        let mut s = Self {
            index,
            picture: Picture::Live,
            handles: vec![],
            about: String::new(),
            note: None,
            preset: None,
            levels: [0.; LEVELS],
            spectrum: None,
            frames: vec![],
            fresh: false,
            tuning: (module.kind == Kind::Tuner)
                .then(|| Box::new(pitch::Reading::new(rate))),
            correlation: 0.,
            peaks: [0.; 2],
            bpm,
            tap: Arc::new(Tap::new(rate)),
            seen: 0,
            module,
        };
        s.work_out();
        s
    }
    fn work_out(&mut self) {
        let m = &self.module;
        let rate = self.tap.rate();
        self.picture = picture::picture_at(m, self.bpm.f64(), POINTS, rate);
        self.handles = picture::handles(m);
        self.about = picture::about(m, rate);
        self.preset = presets::current(m);
        let p = &m.params;
        let size = match m.kind {
            Kind::Spectrum => Some(2048 << (p[5].round() as usize).min(3)),
            Kind::Freeze | Kind::Vocoder | Kind::Resonator => Some(4096),
            _ if matches!(self.picture, Picture::Response { .. }) => Some(4096),
            _ => None,
        };
        if size != self.spectrum.as_ref().map(view::Spectrum::size) {
            self.spectrum = size.map(|n| view::Spectrum::new(n, rate));
        }
        let (view, ms) = (self.tap.view(), rate.f32() / 1000.);
        let frames = match m.kind {
            // Twice the time, to find where the wave begins.
            Kind::Scope => ((p[0] * ms) as usize * 2 + 2048 * rate.fold()).min(view),
            Kind::Vector => ((p[1] * ms) as usize).min(view),
            _ => 0,
        };
        self.frames.resize(frames, [0.; 4]);
    }
    fn held(&self) -> bool {
        let specs = self.module.kind.specs();
        let hold = specs.iter().position(|s| s.name == "Hold");
        hold.is_some_and(|i| self.module.params[i] >= 0.5 && s_switch(&specs[i]))
    }
    fn listen(&mut self, seconds: f32) {
        if let Some(t) = &mut self.tuning {
            t.update(&self.tap, &self.module.params, seconds);
        }
        let count = self.tap.count();
        if count == self.seen {
            return;
        }
        let new = (count - self.seen).min(2048) as usize;
        self.seen = count;
        let mut last = [[0f32; 4]; 2048];
        let fall = (-seconds * 6.).exp();
        self.peaks = self.peaks.map(|v| v * fall);
        if self.tap.read(&mut last[..new]) {
            for f in &last[..new] {
                self.peaks[0] = self.peaks[0].max(f[0].abs()).max(f[1].abs());
                self.peaks[1] = self.peaks[1].max(f[2].abs()).max(f[3].abs());
            }
        }
        for (i, v) in self.levels.iter_mut().enumerate() {
            let now = self.tap.read_level(i);
            // Straight to a deeper reading, and slowly back.
            let rate = if now.abs() > v.abs() {
                1.
            } else {
                seconds * 8.
            };
            *v += (now - *v) * rate.min(1.);
        }
        if self.held() {
            return;
        }
        let p = &self.module.params;
        let kind = self.module.kind;
        if let Some(s) = &mut self.spectrum {
            let mean = |a: f32, b: f32| (a + b) * 0.5;
            if kind == Kind::Spectrum {
                let view = p[4].round() as usize;
                let pick = |f: &[f32; 4]| match view {
                    0 => [f[2], f[3]],
                    1 => [mean(f[2], f[3]), mean(f[2], -f[3])],
                    _ => [mean(f[2], f[3]), 0.],
                };
                s.update(&self.tap, pick, p[1], seconds);
            } else {
                let pick = |f: &[f32; 4]| [mean(f[0], f[1]), mean(f[2], f[3])];
                s.update(&self.tap, pick, 120., seconds);
            }
        }
        if !self.frames.is_empty() && self.tap.read(&mut self.frames) {
            self.fresh = true;
            if kind == Kind::Vector {
                let now = view::correlation(&self.frames).unwrap_or(0.);
                let rate = 1. - (-seconds * 1000. / p[3]).exp();
                self.correlation += (now - self.correlation) * rate;
            }
        }
    }
    /// Whether it listens to an engine at this rate.
    fn runs_at(&self, rate: Rate) -> bool {
        self.tap.rate() == rate
    }
    fn quiet(&mut self) {
        self.levels = [0.; LEVELS];
        self.peaks = [0.; 2];
        if let Some(t) = &mut self.tuning {
            t.now = None;
        }
        if let Some(s) = self
            .spectrum
            .as_mut()
            .filter(|_| self.module.kind != Kind::Spectrum)
        {
            s.clear();
        }
    }
}
fn s_switch(s: &Spec) -> bool {
    s.unit == Unit::Switch
}

struct Grab {
    handle: usize,
    base: Revision,
    from: (f32, f32),
    start: Handle,
    changed: bool,
    /// The last point of a curve that is being drawn.
    draw: Option<usize>,
    /// Directions the pointer went in, far enough to mean it.
    ways: [bool; 2],
}
#[derive(Default)]
pub struct Viewer {
    /// The page is open. Otherwise `shown` are the modules of the tab.
    pub open: bool,
    /// Which band, tap or voice the page shows.
    pub set: usize,
    /// The setting the keys work on.
    pub param: usize,
    /// First device of the row, and the last one it can start with, which the
    /// drawing finds out.
    pub scroll: usize,
    pub limit: std::cell::Cell<usize>,
    /// Whole cards in view.
    pub room: std::cell::Cell<usize>,
    pub shown: Vec<Shown>,
    pub playing: bool,
    place: Option<(Place, Way)>,
    grab: Option<Grab>,
    clock: Option<Instant>,
    sent: Option<Sent>,
    /// The convolver an open file list is for.
    wanted: Option<(Place, Way, u16)>,
    /// Another sound to compare the equalizer's with, if one is chosen.
    pub other: Option<Other>,
}
/// The spectrum of another track or bus.
pub struct Other {
    pub name: String,
    pub spectrum: view::Spectrum,
    feed: Feed,
    /// Where that is now.
    place: Place,
    tap: Arc<Tap>,
}
impl Viewer {
    /// Scroll the row of cards no further than it takes to see this one.
    pub fn follow(&mut self, card: usize) {
        let first = (card + 1).saturating_sub(self.room.get().max(1));
        self.scroll = self.scroll.clamp(first, card);
    }
    /// Whether the page is one that shows another sound as well.
    pub fn compares(&self) -> bool {
        self.open
            && self
                .shown
                .first()
                .is_some_and(|s| s.module.kind == Kind::EqPlus)
    }
    pub fn module(&self, index: usize) -> Option<&Shown> {
        self.shown.iter().find(|s| s.index == index)
    }
    /// The parameter that setting `n` on the page changes. The first one may
    /// choose the set instead.
    pub fn param(&self, n: usize, sets: bool) -> Option<usize> {
        let m = &self.shown.first()?.module;
        let n = n.checked_sub(usize::from(sets))?;
        visible(m, self.set).get(n).copied()
    }
    pub fn grabbed(&self) -> Option<usize> {
        self.grab.as_ref().map(|g| g.draw.unwrap_or(g.handle))
    }
}

/// Why no more bands can be added.
const FULL: &str = "All sixteen bands are in use";

/// The set a parameter belongs to, and its name without the number.
fn split_name(name: &str) -> &str {
    match name.split_once(' ') {
        Some((n, rest)) if n.bytes().all(|c| c.is_ascii_digit()) && !n.is_empty() => rest,
        _ => name,
    }
}
fn numbered(name: &str, number: usize) -> bool {
    let own = name.split_once(' ');
    own.is_some_and(|(n, _)| n.parse() == Ok(number))
}
/// Parameters on the page: all but those of other sets.
fn visible(m: &Module, set: usize) -> Vec<usize> {
    let n = m.params.len();
    let Some((_, first, size, count)) = picture::sets(m) else {
        return (0..n).collect();
    };
    let set = set.min(count - 1);
    if m.kind == Kind::EqPlus {
        let own = (0..eq::FIELDS).map(|f| eq::place(set, f));
        return own.chain(0..first).collect();
    }
    let own = first + set * size;
    // Sets are numbered, whatever comes after them is not.
    let rest = (first..n).filter(|&i| split_name(m.kind.specs()[i].name) == m.kind.specs()[i].name);
    // Settings that a band or tap got later stand behind all sets.
    let later = (first + size * count..n)
        .filter(|&i| m.kind.specs()[i].later)
        .filter(|&i| numbered(m.kind.specs()[i].name, set + 1));
    let own = (own..own + size).chain(later);
    own.chain(0..first).chain(rest).collect()
}
/// The parameter behind setting `n` of the page, unless that chooses the set.
pub(super) fn param(m: &Module, set: usize, n: usize) -> Option<usize> {
    let n = n.checked_sub(usize::from(picture::sets(m).is_some()))?;
    visible(m, set).get(n).copied()
}
/// Whether the page has a setting of this name for a device.
pub(super) fn has(m: &Module, set: usize, label: &str) -> bool {
    let specs = m.kind.specs();
    picture::sets(m).is_some_and(|s| s.0 == label)
        || visible(m, set)
            .iter()
            .any(|&n| split_name(specs[n].name) == label)
}
/// Headings and labels of every setting a device can show, with the kinds that
/// have it, and what a right click does.
pub fn settings() -> Vec<(&'static str, Vec<Kind>, &'static str)> {
    let mut all: Vec<(&'static str, Vec<Kind>, &'static str)> = vec![];
    let mut add = |name, kind, right| match all.iter_mut().find(|x| x.0 == name) {
        Some(x) if x.1.contains(&kind) => {}
        Some(x) => x.1.push(kind),
        None => all.push((name, vec![kind], right)),
    };
    for kind in Kind::ALL {
        if let Some((name, ..)) = picture::sets(&Module::new(kind)) {
            add(name, kind, "goes back one");
        }
        for s in kind.specs() {
            let right = match s.unit {
                Unit::Choice(_) => "goes back one",
                _ => "",
            };
            add(split_name(s.name), kind, right);
        }
    }
    all
}
/// Give every module of a loaded device an address nothing else uses.
fn fresh_ids(m: &mut Module, p: &Patch, used: &mut Vec<u16>) {
    let id = (0..u16::MAX).find(|id| p.index_of(*id).is_none() && !used.contains(id));
    m.id = id.unwrap_or_default();
    used.push(m.id);
    for m in m.chains.iter_mut().flatten() {
        fresh_ids(m, p, used);
    }
}

/// A sound with nothing but this device.
pub(super) fn lone(mut m: Module) -> Patch {
    fresh_ids(&mut m, &Patch::default(), &mut vec![]);
    Patch {
        enabled: true,
        modules: vec![m],
        ..Patch::default()
    }
}
/// Put the only device of a sound in place of the one at `at`.
pub(super) fn take(
    e: &mut Editor,
    p: &mut Patch,
    at: usize,
    mut one: Patch,
) -> Result<&'static str> {
    ensure!(
        one.modules.len() == 1,
        "This slot holds a whole sound. Load it on the Library page"
    );
    let mut new = one.modules.remove(0);
    let m = p.module(at).context("Add a device first")?;
    ensure!(
        m.chains.iter().all(Vec::is_empty),
        "Remove the devices inside this split first"
    );
    let (id, same) = (m.id, new.kind == m.kind);
    let mut used = vec![id];
    for m in new.chains.iter_mut().flatten() {
        fresh_ids(m, p, &mut used);
    }
    let held = new.hosted.is_some() && !new.on;
    (new.id, new.on) = (id, !held);
    *p.module_mut(at).unwrap() = new;
    if !same {
        p.routes.retain(|r| r.module != id);
    }
    (e.param, e.chain, e.set) = (0, 0, 0);
    Ok("Device loaded")
}
/// What the page's controls do to a copy of the sound. The first of them are
/// the same for every device.
pub(super) fn edit(
    e: &mut Editor,
    p: &mut Patch,
    i: usize,
    d: i32,
    fine: bool,
    dir: &Path,
) -> Result<String> {
    let f = e.focus(p);
    if i == 4 && d > 0 {
        p.enabled |= p.is_empty();
        e.module = p.insert(f.module, Module::new(Kind::EqPlus))?;
        (e.param, e.chain, e.set) = (0, 0, 0);
        return Ok("Device added. Choose its family and type".into());
    }
    let at = f.module.context("Add a device first")?;
    let m = p.module_mut(at).unwrap();
    let retype = |e: &mut Editor, p: &mut Patch, kind: Kind| -> Result<String> {
        let m = p.module_mut(at).unwrap();
        ensure!(
            m.chains.iter().all(Vec::is_empty),
            "Remove the devices inside this split first"
        );
        ensure!(m.hosted.is_none(), super::PLUGIN);
        let (id, on) = (m.id, m.on);
        *m = Module {
            id,
            on,
            ..Module::new(kind)
        };
        p.routes.retain(|r| r.module != id);
        (e.param, e.chain, e.set) = (0, 0, 0);
        Ok(catalog::title(kind).into())
    };
    let family = catalog::family(m.kind);
    match i {
        0 => m.on = !m.on,
        1 => {
            let all = &catalog::FAMILIES;
            let next = choices::pick(family, d, all.len(), |i| all[i].0)?;
            return retype(e, p, catalog::FAMILIES[next].1[0]);
        }
        2 => {
            let all = catalog::FAMILIES[family].1;
            let kind = choices::turn(all, &m.kind, d, |k| catalog::title(*k))?;
            return retype(e, p, kind);
        }
        3 => {
            let count = presets::list(m.kind).len();
            ensure!(count > 0, "This device has no factory settings");
            let now = presets::current(m);
            let step = || {
                Ok(match now {
                    Some(now) => cycle(now, d, count),
                    None if d > 0 => 0,
                    None => count - 1,
                })
            };
            let all = presets::list(m.kind);
            let next = choices::choose(now, count, |i| all[i].0, step)?;
            let name = presets::apply(m, next).context("Missing factory setting")?;
            return Ok(format!("{name} loaded"));
        }
        4 => {
            p.remove(at);
            e.module = at.saturating_sub(1);
            (e.param, e.chain, e.set) = (0, 0, 0);
            return Ok("Device removed".into());
        }
        5 => e.module = p.shift(at, d).unwrap(),
        6 | 7 => {
            ensure!(m.kind.splits(), "Choose a split to work on its chains");
            if i == 6 {
                let name = |i: usize| match m.kind.parts().get(i) {
                    Some(name) => name.to_string(),
                    None => (i + 1).to_string(),
                };
                e.chain = choices::pick(f.chain, d, m.chains.len(), name)?;
            } else {
                ensure!(d > 0, "Select a device inside to remove it");
                e.module = p.nest(at, f.chain, Module::new(Kind::EqPlus))?;
                (e.param, e.chain, e.set) = (0, 0, 0);
                return Ok("Device added inside the split".into());
            }
        }
        8 => e.slot = choices::pick(e.slot, d, SLOTS, super::slot_name)?,
        9 => {
            store(dir, e.slot % SLOTS, &(lone(m.clone()), Modulators::default()))?;
            return Ok("Device saved in ~/Music/TrackCraft/Skia/Sounds".into());
        }
        10 => {
            let one = recall(dir, e.slot % SLOTS)?.0;
            return Ok(take(e, p, at, one)?.into());
        }
        // A plain split chooses its routing here, as on the Modules page.
        11 if m.kind == Kind::Split => {
            modules(e, p, 8, d)?;
        }
        11 => {
            ensure!(m.kind == Kind::Convolver, "Only a convolver takes a file");
            m.impulse = None;
            m.params[1] = m.kind.specs()[1].default;
            return Ok("File removed. A built-in impulse takes its place".into());
        }
        _ => {
            let mut n = i - 12;
            if let Some((_, _, _, count)) = picture::sets(m) {
                if n == 0 {
                    let name = |i: usize| (i + 1).to_string();
                    e.set = choices::pick(e.set.min(count - 1), d, count, name)?;
                    e.param = visible(m, e.set)[0];
                    return Ok(String::new());
                }
                n -= 1;
            }
            let param = *visible(m, e.set).get(n).context("Unknown control")?;
            e.param = param;
            let spec = &m.kind.specs()[param];
            m.params[param] = choices::settings::setting(spec, m.params[param], d, fine)?;
        }
    }
    Ok(String::new())
}

/// Where the page of a device has the source of its key, where that is taken,
/// and the key itself. Nothing with chains of its own takes a key.
fn key_slots(m: &Module) -> [Option<usize>; 3] {
    if !m.kind.takes_key() {
        return [None; 3];
    }
    let free = !matches!(m.kind, Kind::EqPlus | Kind::Convolver) && !midi_out::sends(m.kind);
    [Some(TAKES), Some(TAKES + 1), free.then_some(LAST)]
}
/// Whether something of the key takes the place of the impulse file.
pub(super) fn last_is_key(m: &Module) -> bool {
    key_slots(m).contains(&Some(LAST))
}
/// Whether the page has this one of them.
pub(super) fn keyed(m: &Module, label: &str) -> bool {
    let labels = ["Key from", "Taken", sources::HEAR];
    let at = labels.iter().position(|l| *l == label);
    at.is_some_and(|at| key_slots(m)[at].is_some())
}

impl Studio {
    pub(super) fn device_tools(&self, p: &Patch, f: &Focus) -> Vec<Tool> {
        let e = &self.sound;
        let m = f.module.and_then(|i| p.module(i));
        let none = || "None".to_string();
        let used = self.sound_slot_used();
        let split = m.filter(|m| m.kind.splits());
        let on = m.is_some_and(|m| m.on);
        let preset = m.map_or_else(none, |m| match presets::current(m) {
            Some(i) => presets::list(m.kind)[i].0.into(),
            None if presets::list(m.kind).is_empty() => none(),
            None if m.params == Module::new(m.kind).params => "Default".into(),
            None => "Own".into(),
        });
        let file = m.and_then(|m| m.impulse.as_ref());
        let mut out = vec![
            tool("Device", "Power", if on { "On" } else { "Off" }, on),
            tool(
                "Device",
                "Family",
                m.map_or("None", |m| catalog::FAMILIES[catalog::family(m.kind)].0),
                false,
            ),
            tool(
                "Device",
                "Type",
                m.map_or("None".into(), |m| m.title()),
                false,
            ),
            tool("Device", "Preset", preset, false),
            tool("Chain", "Add or remove", p.len(), false),
            tool(
                "Chain",
                "Move",
                f.module
                    .map_or_else(none, |i| format!("{} of {}", i + 1, p.len())),
                false,
            ),
            tool(
                "Chain",
                "Edit chain",
                split.map_or_else(none, |m| match m.kind.parts().get(f.chain) {
                    Some(name) => name.to_string(),
                    None => (f.chain + 1).to_string(),
                }),
                false,
            ),
            tool(
                "Chain",
                "Add inside",
                split
                    .and_then(|m| m.chains.get(f.chain))
                    .map_or_else(none, |c| c.len().to_string()),
                false,
            ),
            tool("Slots", "Slot", e.slot % SLOTS + 1, false),
            tool(
                "Slots",
                "Save device",
                if used { "In use" } else { "Empty" },
                false,
            ),
            tool(
                "Slots",
                "Load device",
                if used { "Ready" } else { "Empty" },
                false,
            ),
            match m {
                Some(m) if m.kind == Kind::Split => {
                    tool("Slots", "Split routing", m.routing.name(), false)
                }
                Some(m) if m.kind == Kind::HardwareSynth => {
                    let port = m.port.as_ref().map(|p| self.port_name(p));
                    let name = port.unwrap_or_else(none);
                    tool("Slots", "Notes to port", name, m.port.is_some())
                }
                Some(m) if midi_out::sends(m.kind) => {
                    let port = m.port.as_ref().map(|p| self.port_name(p));
                    let name = port.unwrap_or_else(none);
                    tool("Slots", "To port", name, m.port.is_some())
                }
                Some(m) if m.kind == Kind::VoltSynth => {
                    let name = m.tuning.as_ref().map_or_else(none, |t| t.name.clone());
                    tool("Slots", "Name tuning", name, m.tuning.is_some())
                }
                Some(m) if m.kind == Kind::EqPlus => {
                    let other = self.viewer.other.as_ref();
                    let name = other.map_or_else(none, |o| o.name.clone());
                    tool("Slots", "Reference", name, other.is_some())
                }
                _ => tool(
                    "Slots",
                    "Impulse file",
                    match (m, file) {
                        (_, Some(i)) => i.name.clone(),
                        (Some(m), None) if m.kind == Kind::Convolver => "Choose".into(),
                        _ => none(),
                    },
                    file.is_some(),
                ),
            },
        ];
        let Some(m) = m else { return out };
        if m.kind == Kind::Receiver {
            // It has no chains, and somewhere to take its sound from instead.
            let key = m.tap.map_or(Source::None, |t| t.key);
            out[TAKES] = tool("Chain", "Takes from", self.key_name(key), m.tap.is_some());
            let who = Who::Device(self.sound_owner(), self.sound_way(), m.id);
            out[TAKES + 1] = tool("Chain", "Taken", self.source_place(who), false);
        }
        let who = Who::Device(self.sound_owner(), self.sound_way(), m.id);
        let [from, taken, hear] = key_slots(m);
        if let Some(i) = from {
            let own = m.tap.is_some() && m.asks();
            out[i] = tool(out[i].group, "Key from", self.heard_name(who), own);
        }
        if let Some(i) = taken {
            out[i] = tool(out[i].group, "Taken", self.source_place(who), false);
        }
        if let Some(i) = hear {
            out[i] = self.source_meter(out[i].group);
        }
        if m.kind == Kind::VoltSynth {
            // Nor has it any chains, but an oscillator that wants to be in tune.
            let name = m.tuning.as_ref().map_or_else(none, |t| t.name.clone());
            out[TAKES] = tool("Chain", "Tuned by", name, m.tuning.is_some());
            let at = self.tuner_active();
            let state = if at { "Stop" } else { "Start" };
            out[TAKES + 1] = tool("Chain", "Calibrate", state, at);
        }
        if let Some((name, _, _, count)) = picture::sets(m) {
            let set = e.set.min(count - 1);
            out.push(tool(GROUP, name, format!("{} of {count}", set + 1), false));
        }
        let specs = m.kind.specs();
        for n in visible(m, e.set) {
            let routed = p
                .routes
                .iter()
                .any(|r| r.module == m.id && r.param as usize == n);
            out.push(tool(
                GROUP,
                split_name(specs[n].name),
                self.setting_text(m, n),
                routed,
            ));
        }
        out
    }

    /// Controls that choose something outside of the computer: the connectors
    /// of hardware devices and the port for the notes. False for all others.
    pub(super) fn outside(&mut self, p: &mut Patch, i: usize, d: i32) -> Result<bool> {
        let Some(at) = self.sound.focus(p).module else {
            return Ok(false);
        };
        let Some(m) = p.module_mut(at) else {
            return Ok(false);
        };
        let ported = m.kind == Kind::HardwareSynth || midi_out::sends(m.kind);
        if i == FIXED - 1 && ported {
            m.port = self.note_port(m.port.as_deref(), d)?;
            return Ok(true);
        }
        if m.kind == Kind::VoltSynth && i == 4 + TAKES {
            self.tuning_step(m, d)?;
            return Ok(true);
        }
        let n = i.checked_sub(FIXED);
        let Some(n) = n.and_then(|n| param(m, self.sound.set, n)) else {
            return Ok(false);
        };
        let Some(next) = self.setting_step(m, n, d) else {
            return Ok(false);
        };
        m.params[n] = next?;
        self.sound.param = n;
        Ok(true)
    }

    /// What the controls for a calibration do. False for all others.
    pub(super) fn tuner_tool(&mut self, i: usize) -> Option<Result<()>> {
        let own = self.sound_at().1.is_some_and(|m| m.kind == Kind::VoltSynth);
        match i {
            _ if !own => None,
            i if i == 4 + TAKES + 1 => Some(self.tuner_press()),
            i if i == FIXED - 1 => Some(self.tuning_ask()),
            _ => None,
        }
    }
    /// What the controls for the key of a device do. None for all others.
    pub(super) fn key_tool(&mut self, i: usize, d: i32) -> Option<Result<()>> {
        let m = self.sound_at().1?;
        let i = Some(i.checked_sub(4)?);
        let who = Who::Device(self.sound_owner(), self.sound_way(), m.id);
        match key_slots(m).iter().position(|s| *s == i)? {
            0 => Some(self.source_tool(who, d)),
            1 => Some(self.source_turn_place(who, d)),
            _ => Some(self.source_hear()),
        }
    }
    /// Whether this control is one of the two that receivers have.
    pub(super) fn receiver_tool(&self, i: usize) -> bool {
        let receives = self.sound_at().1.is_some_and(|m| m.kind == Kind::Receiver);
        receives && (TAKES..TAKES + 2).contains(&(i.wrapping_sub(4)))
    }
    /// Another source for the receiver on the page, or another place in it.
    pub(super) fn receiver_turn(&mut self, i: usize, d: i32) -> Result<()> {
        let m = self.sound_at().1.context("Add a device first")?;
        let who = Who::Device(self.sound_owner(), self.sound_way(), m.id);
        match i - 4 == TAKES {
            true => self.source_tool(who, d),
            false => self.source_turn_place(who, d),
        }
    }

    /// Every sound that the one on the page can be compared with, in the order
    /// in which receivers and side chains go through them.
    fn others(&self) -> Vec<(Feed, Place, String)> {
        let own = self.sound_owner();
        let buses = &self.now.session.routing.buses;
        let all = self.feeds().into_iter().filter(|f| *f != Feed::of(own));
        all.filter_map(|feed| {
            let place = match feed {
                Feed::Nothing => return None,
                Feed::Track(i) => Place::Track(i),
                // A bus without a device has nothing that could show its sound.
                Feed::Bus(id) => {
                    let at = buses.iter().position(|b| b.id == id)?;
                    let p = &buses[at].effects;
                    (p.enabled && !p.is_empty()).then_some(Place::Bus(at))?
                }
            };
            Some((feed, place, self.feed_name(feed)))
        })
        .collect()
    }
    /// Choose the next sound to compare with, or none. Nothing is edited.
    pub(super) fn reference_step(&mut self, d: i32) -> Result<()> {
        let all = self.others();
        ensure!(!all.is_empty(), "There is no other track to compare with");
        let old = self.viewer.other.as_ref();
        let at = old.and_then(|o| all.iter().position(|a| a.0 == o.feed));
        let name = |i: usize| match i.checked_sub(1) {
            None => choices::Row::new("None"),
            Some(i) => {
                let group = match all[i].1 {
                    Place::Track(_) => "Tracks",
                    Place::Bus(_) => "Buses",
                };
                choices::Row::new(&all[i].2).within(group).id(i as u64)
            }
        };
        let next = choices::pick(at.map_or(0, |i| i + 1), d, all.len() + 1, name)?;
        let other = next.checked_sub(1).map(|i| all[i].clone());
        self.status = match &other {
            Some((.., name)) => format!("The line behind the curve is {name}"),
            None => "No other spectrum is shown".into(),
        };
        let rate = self.now.session.chosen;
        self.viewer.other = other.map(|(feed, place, name)| Other {
            name,
            spectrum: view::Spectrum::new(4096, rate),
            feed,
            place,
            tap: Arc::new(Tap::new(rate)),
        });
        Ok(())
    }
    /// Whether the page is what the keys and the pointer work on.
    pub(in crate::studio) fn device_open(&self) -> bool {
        self.tab == Tab::Tools(6)
            && !self.hosted_open()
            && self.sound.page % PAGES.len() == DEVICE
            && self.panel.browser.is_none()
            && !self.layout.mixing()
    }
    /// Open the page for one module of the selected track.
    pub fn open_device(&mut self, index: usize) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        self.action(Action::Tab(Tab::Tools(6)))?;
        self.sound.bus = None;
        self.sound.page = DEVICE;
        self.sound.module = index;
        (self.sound.param, self.sound.chain, self.sound.set) = (0, 0, 0);
        self.status = "Left click raises, right click lowers, Ctrl makes fine steps".into();
        self.hosted_instead();
        Ok(())
    }
    /// Choose a device without showing its page.
    pub(in crate::studio) fn sound_choose(&mut self, index: usize) {
        if std::mem::replace(&mut self.sound.module, index) != index {
            (self.sound.param, self.sound.chain, self.sound.set) = (0, 0, 0);
        }
    }
    /// The same for the effects of a bus.
    pub fn open_bus_device(&mut self, bus: u16, index: usize) -> Result<()> {
        self.open_device(index)?;
        self.sound.bus = Some(bus);
        self.hosted.close();
        self.hosted_instead();
        Ok(())
    }

    /// Follow the selection, the session and what is playing.
    pub(crate) fn device_tick(&mut self) {
        self.carry_tick();
        let open = self.device_open();
        let tab = self.tab == Tab::Devices;
        let (place, way) = (self.sound_place(), self.sound_way());
        let bpm = self.now.session.bpm_at(self.cursor);
        let rate = self.now.session.chosen;
        let mut wanted = vec![];
        if let Some(p) = self.sound_patch().filter(|_| open || tab) {
            if open {
                wanted.extend(self.sound.focus(p).module);
            } else {
                // The row is drawn from no later than where its end is in view.
                let first = self.viewer.scroll.min(self.viewer.limit.get());
                wanted.extend(self.card_modules(first, p).take(WATCHED));
            }
        }
        let mut patch = self.sound_patch().cloned();
        if let Some(p) = &mut patch {
            // Graphs show what is heard: settings where their curves are.
            for &i in &wanted {
                self.device_follow(p, i);
            }
        }
        let owner = self.sound_owner();
        let note = |i: &usize| {
            let m = patch.as_ref()?.module(*i)?;
            let volts = self.volts_note(owner, way, m);
            volts
                .or_else(|| self.sender_note(owner, way, m))
                .or_else(|| super::nest::loops::note(m, bpm, rate))
        };
        let mut notes: Vec<_> = wanted.iter().map(note).collect();
        // A track that was moved is found again by its name.
        if let Some(mut o) = self.viewer.other.take() {
            let all = self.others();
            let named = |a: &&(Feed, Place, String)| a.2 == o.name;
            let found = all.iter().find(|a| a.0 == o.feed && a.2 == o.name);
            if let Some(a) = found.or(all.iter().find(named)) {
                (o.feed, o.place) = (a.0, a.1);
                if o.tap.rate() != rate {
                    o.tap = Arc::new(Tap::new(rate));
                    o.spectrum = view::Spectrum::new(4096, rate);
                }
                self.viewer.other = Some(o);
            }
        }
        let v = &mut self.viewer;
        v.open = open;
        v.set = self.sound.set;
        v.param = self.sound.param;
        v.playing = self.handplay.sounding(&self.play).is_some();
        let same_place = v.place.replace((place, way)) == Some((place, way));
        let mut old = std::mem::take(&mut v.shown);
        for (index, note) in wanted.into_iter().zip(notes.drain(..)) {
            let Some(m) = patch.as_ref().and_then(|p| p.module(index)) else {
                continue;
            };
            let found = old
                .iter()
                .position(|s| {
                    let same = s.module.id == m.id && s.module.kind == m.kind;
                    same_place && same && s.runs_at(rate)
                });
            let mut shown = match found {
                Some(i) => {
                    let mut s = old.swap_remove(i);
                    s.index = index;
                    if s.module != *m || s.bpm != bpm {
                        s.module = m.clone();
                        s.bpm = bpm;
                        s.work_out();
                    }
                    s
                }
                None => Shown::new(index, m.clone(), (bpm, rate)),
            };
            shown.note = note;
            v.shown.push(shown);
        }
        let now = Instant::now();
        let seconds = v
            .clock
            .replace(now)
            .map_or(0.016, |t| now.duration_since(t).as_secs_f32())
            .min(0.25);
        let Some(play) = self.handplay.sounding(&self.play) else {
            if v.sent.take().is_some() {
                v.shown.iter_mut().for_each(Shown::quiet);
            }
            return;
        };
        // The worker keeps what it was told, until playback starts anew.
        // It hears everything that some window shows.
        let mut all: Vec<_> = v.heard().collect();
        all.extend(self.windows.others().flat_map(|o| o.viewer().heard()));
        self.mixer.pool.join(&mut all);
        all.sort_by_key(|x| Arc::as_ptr(&x.3));
        let list: Vec<_> = all.iter().map(|x| (x.2, Arc::as_ptr(&x.3))).collect();
        let sent = (std::ptr::from_ref(play.routing()) as usize, way, list);
        if v.sent.as_ref() != Some(&sent) {
            play.watch(all);
            v.sent = Some(sent);
        }
        v.shown.iter_mut().for_each(|s| s.listen(seconds));
        if let Some(o) = &mut v.other {
            // Slow enough to show what the other track is like as a whole. It
            // stays when playback ends.
            let pick = |f: &[f32; 4]| [(f[2] + f[3]) * 0.5, 0.];
            o.spectrum.update(&o.tap, pick, 400., seconds);
        }
    }

    /// Put the settings of a module where their curves have them now.
    fn device_follow(&self, p: &mut Patch, index: usize) {
        if let Some(m) = p.module_mut(index) {
            self.device_moved(self.sound_owner(), self.sound_way(), m);
        }
    }
    /// The same for a module of any track or bus.
    fn device_moved(&self, owner: auto::Owner, way: Way, m: &mut Module) {
        for n in 0..m.params.len() {
            let param = address(m, n).under(way);
            if let Some(v) = self.curve_now(owner, &param) {
                m.params[n] = m.kind.specs()[n].land(v);
            }
        }
    }
    /// While playing, hand over new parameter values without building the
    /// graph again. True if that was all there was to do.
    pub(crate) fn sound_sync(&mut self) -> bool {
        let (Some(play), Some(base)) = (&self.play, &self.live.base) else {
            return false;
        };
        let new = &self.now.session;
        if play.done() || base.tracks.len() != new.tracks.len() {
            return false;
        }
        let mut work = vec![];
        // The old session with the new values must be the new session.
        let mut plain = new.clone();
        let tracks = plain.tracks.iter_mut().zip(&base.tracks).enumerate();
        for (i, (new, old)) in tracks {
            // The same chains, down to the last one inside of others.
            let ways: Vec<Way> = old.lane.walk().iter().map(|w| w.0).collect();
            for way in ways {
                let path = way.path();
                let new = new.lane.within_mut(path);
                let Some((new, old)) = new.zip(old.lane.within(path)) else {
                    return false;
                };
                if new.sound != old.sound {
                    let Some(changes) = new.sound.changes(&old.sound) else {
                        return false;
                    };
                    work.push((Place::Track(i), way, changes));
                    new.sound = old.sound.clone();
                }
            }
        }
        let buses = plain.routing.buses.iter_mut().zip(&base.routing.buses);
        for (i, (new, old)) in buses.enumerate() {
            if new.effects != old.effects {
                let Some(changes) = new.effects.changes(&old.effects) else {
                    return false;
                };
                work.push((Place::Bus(i), Way::default(), changes));
                new.effects = old.effects.clone();
            }
        }
        if work.is_empty() || !unchanged(base, &plain) {
            return false;
        }
        for (place, way, changes) in work {
            play.set_sound(place, way, changes);
        }
        self.live.base = Some(self.now.session.clone());
        true
    }

    // -------------------------------------------------------------- pointer

    fn plot(&self) -> Option<Hit> {
        let plot = Device(Part::Plot);
        self.hits.iter().find(|h| h.action == plot).copied()
    }
    /// Frequency or level, and gain, under a place in the graph.
    fn under(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let h = self.plot()?;
        let s = self.viewer.shown.first()?;
        let (tx, ty) = ((x - h.x) / h.w, 1. - (y - h.y) / h.h);
        Some(match &s.picture {
            Picture::Response { range, .. } => {
                let (low, high) = picture::RANGE;
                (
                    low * (high / low).xpowf(tx),
                    range.0 + (range.1 - range.0) * ty,
                )
            }
            Picture::Levels { low, .. } => (low * (1. - tx), low * (1. - ty)),
            Picture::Pad { .. } => (tx, ty),
            _ => return None,
        })
    }
    /// `hand` if a curve can take what is done.
    fn device_ready(&self, hand: bool) -> Result<()> {
        let hand = hand && self.armed();
        ensure!(
            !self.live.running || hand,
            "Stop the performance before editing"
        );
        ensure!(
            !self.recording() && !self.midi_recording(),
            "Stop recording first"
        );
        Ok(())
    }
    pub(crate) fn device_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Handle(i) => {
                self.device_ready(true)?;
                self.device_choose(i);
                let start = self.viewer.shown.first().and_then(|s| s.handles.get(i));
                let start = *start.context("Nothing to move here")?;
                self.viewer.grab = Some(Grab {
                    handle: i,
                    base: self.now.clone(),
                    from: (x, y),
                    start,
                    changed: false,
                    draw: None,
                    ways: [false; 2],
                });
            }
            Part::Plot => {
                // A click on the empty graph puts the next free band there.
                let shown = self.viewer.shown.first();
                if shown.is_some_and(|s| s.module.kind == Kind::Contour) {
                    return self.device_draw_from(x, y);
                }
                self.device_ready(false)?;
                if let Some((hz, db)) = self.under(x, y) {
                    self.device_band(hz, db)?;
                }
            }
            // On a card of the row it opens once it is let go, unless it was
            // dragged somewhere else.
            Part::Open(i) if self.on_devices() => self.carry_module(i, (x, y))?,
            Part::Open(i) => self.open_device(i)?,
            Part::Power(i) => {
                self.device_ready(false)?;
                let mut p = self.sound_patch().context("Select a track")?.clone();
                let m = p.module_mut(i).context("This device is gone")?;
                m.on = !m.on;
                self.sound_apply(p)?;
            }
            Part::Scroll(d) => self.device_scroll(d),
            // The keys go where the click was.
            Part::Row => (self.nest.focus, self.nest.cards) = (true, true),
        }
        Ok(())
    }
    /// Switch on the next free band of an equalizer.
    fn device_band(&mut self, hz: f32, db: f32) -> Result<()> {
        let focus = self.sound_patch().and_then(|p| {
            let at = self.sound.focus(p).module?;
            p.module(at).filter(|m| m.kind == Kind::EqPlus)?;
            Some((p.clone(), at))
        });
        let Some((mut p, at)) = focus else {
            return Ok(());
        };
        let m = p.module_mut(at).unwrap();
        let free = (0..eq::ALL).find(|b| eq::kind(&m.params, *b) == 0);
        let band = free.context(FULL)?;
        let at = eq::place(band, 0);
        let specs = m.kind.specs();
        m.params[at] = 1.;
        m.params[at + 1] = hz.clamp(specs[at + 1].min, specs[at + 1].max);
        m.params[at + 2] = db.clamp(specs[at + 2].min, specs[at + 2].max);
        (m.params[at + 3], m.params[at + 5]) = (1., 0.);
        self.sound.set = band;
        self.sound.param = at + 2;
        self.sound_apply(p)?;
        self.status = format!("Band {} added. Drag it, or use the arrow keys", band + 1);
        Ok(())
    }
    /// Right click: a handle goes back to rest, a row button the other way.
    pub(crate) fn device_secondary(&mut self, part: Part) -> Result<()> {
        self.device_release()?;
        match part {
            Part::Handle(i) => {
                self.device_ready(false)?;
                self.device_choose(i);
                let mut p = self.sound_patch().context("Select a track")?.clone();
                let at = self.sound.focus(&p).module.context("Add a device first")?;
                let m = p.module_mut(at).unwrap();
                let specs = m.kind.specs();
                if m.kind == Kind::EqPlus {
                    m.params[eq::place(i, 0)] = 0.;
                    m.params[eq::place(i, eq::EACH)] = 0.;
                } else if let Some(h) = picture::handles(m).get(i) {
                    for n in [h.across, h.up].into_iter().flatten() {
                        m.params[n] = specs[n].default;
                    }
                }
                self.sound_apply(p)
            }
            Part::Scroll(d) => {
                self.device_scroll(-d);
                Ok(())
            }
            Part::Open(i) | Part::Power(i) => self.open_device(i),
            _ => Ok(()),
        }
    }
    fn device_choose(&mut self, handle: usize) {
        let kind = self.viewer.shown.first().map(|s| s.module.kind);
        if kind == Some(Kind::EqPlus) {
            self.sound.set = handle;
        }
        if kind == Some(Kind::Contour) {
            self.sound.set = handle / contour::EACH;
        }
        if let Some(n) = self
            .viewer
            .shown
            .first()
            .and_then(|s| s.handles.get(handle).and_then(|h| h.across.or(h.up)))
        {
            self.sound.param = n;
        }
    }
    /// Press on the graph of a drawn curve, which starts to follow the pointer.
    fn device_draw_from(&mut self, x: f32, y: f32) -> Result<()> {
        self.device_ready(true)?;
        let start = self.viewer.shown.first().and_then(|s| s.handles.first());
        let start = *start.context("Nothing to move here")?;
        self.viewer.grab = Some(Grab {
            handle: 0,
            base: self.now.clone(),
            from: (x, y),
            start,
            changed: false,
            draw: None,
            ways: [false; 2],
        });
        self.device_draw(x, y)
    }
    /// Put the points between the last place of the pointer and this one on a
    /// line. The curve with the chosen points is the one that is drawn.
    fn device_draw(&mut self, x: f32, y: f32) -> Result<()> {
        let (Some((hz, db)), Some(g)) = (self.under(x, y), &self.viewer.grab) else {
            return Ok(());
        };
        let second = self.sound.set >= contour::POINTS / contour::EACH;
        let first = usize::from(second) * contour::POINTS;
        let to = first + contour::nearest(hz);
        let from = g.draw.unwrap_or(to);
        let shown = self.viewer.shown.first().context("This device is gone")?;
        let specs = shown.module.kind.specs();
        let old = shown.module.params[contour::HEAD + from];
        let fit = |n: usize, v: f32| v.clamp(specs[n].min, specs[n].max);
        let changes: Vec<_> = (from.min(to)..=from.max(to))
            .filter(|i| *i != from || from == to)
            .map(|i| {
                let t = (i as f32 - from as f32) / (to as f32 - from as f32);
                let n = contour::HEAD + i;
                let v = if from == to { db } else { old + (db - old) * t };
                (n, fit(n, v))
            })
            .collect();
        self.device_choose(to);
        if let Some(g) = &mut self.viewer.grab {
            (g.changed, g.draw) = (true, Some(to));
        }
        self.device_put(changes, Hold::Drag)
    }
    pub(in crate::studio) fn device_scroll(&mut self, d: i32) {
        let v = &mut self.viewer;
        let last = v.limit.get();
        v.scroll = (v.scroll.min(last) as i32 + d).clamp(0, last as i32) as usize;
    }
    /// Move a handle: values in the units of the graph. While curves are being
    /// written they get the movement, and the settings stay where they are.
    fn device_place(
        &mut self,
        h: &Handle,
        (x, y): (Option<f32>, Option<f32>),
        wide: f32,
        how: Hold,
    ) -> Result<()> {
        let mut p = self.sound_patch().context("Select a track")?.clone();
        let at = self.sound.focus(&p).module.context("Add a device first")?;
        // Steps are taken from what is shown, which a curve may have moved.
        self.device_follow(&mut p, at);
        let shown = p.module(at).context("This device is gone")?;
        let specs = shown.kind.specs();
        let m = shown;
        let mut changes = vec![];
        for (n, v) in [(h.across, x), (h.up, y)] {
            if let (Some(n), Some(v)) = (n, v) {
                let v = if v.is_finite() { v } else { m.params[n] };
                // A de-esser draws its range downwards.
                changes.push((n, v.clamp(specs[n].min, specs[n].max)));
            }
        }
        if let Some(n) = h.wide.filter(|_| wide != 0.) {
            let (s, v) = (&specs[n], m.params[n]);
            changes.push((
                n,
                if s.stepped() {
                    // From one entry of a list to the next, not around its ends.
                    (v + wide.signum()).clamp(s.min, s.max)
                } else {
                    s.value(s.norm(v) + wide)
                },
            ));
        }
        self.device_put(changes, how)
    }
    /// Give settings of the module on the page new values. While curves are
    /// being written they get the movement.
    fn device_put(&mut self, changes: Vec<(usize, f32)>, how: Hold) -> Result<()> {
        let p = self.sound_patch().context("Select a track")?;
        let at = self.sound.focus(p).module.context("Add a device first")?;
        let (place, way) = (self.sound_place(), self.sound_way());
        let m = p.module(at).context("This device is gone")?.clone();
        let m = &m;
        let specs = m.kind.specs();
        if self.armed() {
            let owner = self.sound_owner();
            let mut moves = vec![];
            for (n, v) in changes {
                let param = address(m, n).under(way);
                if auto::fixed(&self.now.session, owner, &param).is_none() {
                    moves.push((param, specs[n].norm(v)));
                }
            }
            for (param, v) in moves {
                self.take_hold(owner, param, v, how);
            }
            return Ok(());
        }
        let m = sound_mut(&mut self.now.session, place, way).and_then(|p| p.module_mut(at));
        let m = m.context("This device is gone")?;
        let mut moved = vec![];
        for (n, v) in changes {
            if m.params[n] != v {
                m.params[n] = v;
                moved.push((m.id, n, v));
            }
        }
        if let Some(play) = self.handplay.sounding(&self.play).filter(|_| !moved.is_empty()) {
            play.set_sound(place, way, moved);
        }
        Ok(())
    }
    pub(crate) fn device_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(g) = &self.viewer.grab else {
            return false;
        };
        if g.draw.is_some() {
            let _ = self.device_draw(x, y);
            return true;
        }
        let (from, start, i) = (g.from, g.start, g.handle);
        self.hover = Some(Device(Part::Handle(i)));
        if !g.changed && (x - from.0).abs().max((y - from.1).abs()) < 2. {
            return true;
        }
        let (Some(a), Some(b)) = (self.under(from.0, from.1), self.under(x, y)) else {
            return true;
        };
        let levels = matches!(
            self.viewer.shown.first().map(|s| &s.picture),
            Some(Picture::Levels { .. } | Picture::Pad { .. })
        );
        // By how far the pointer went, so a handle never jumps to it.
        let to = if levels {
            start.x + b.0 - a.0
        } else {
            start.x * b.0 / a.0
        };
        let slow = if self.midi.roll.mods.shift { 0.2 } else { 1. };
        let up = start.y + (b.1 - a.1) * slow;
        let mut ways = [true; 2];
        let armed = self.armed();
        if let Some(g) = &mut self.viewer.grab {
            g.changed = true;
            g.ways[0] |= (x - from.0).abs() >= 4.;
            g.ways[1] |= (y - from.1).abs() >= 4.;
            if armed {
                ways = g.ways;
            }
        }
        let to = (ways[0].then_some(to), ways[1].then_some(up));
        let _ = self.device_place(&start, to, 0., Hold::Drag);
        true
    }
    pub(crate) fn device_release(&mut self) -> Result<()> {
        if let Some(g) = self.viewer.grab.take() {
            let (place, way) = (self.sound_place(), self.sound_way());
            if g.changed && self.envelope_writing() {
                self.let_go();
                return Ok(());
            }
            let of = |s| sound_of(s, place, way);
            if g.changed && of(&g.base.session) != of(&self.now.session) {
                self.commit(g.base);
                // The engine has the values already.
                return self.rebuild();
            }
        }
        Ok(())
    }
    /// The wheel over the row of devices moves it, over the page it changes
    /// what lies under it. None anywhere else.
    pub(crate) fn device_wheel(
        &mut self,
        x: f32,
        y: f32,
        across: f32,
        up: f32,
    ) -> Option<Result<()>> {
        let top = self.hit(x, y)?.action;
        let inside = |h: &&Hit| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h;
        let row = |h: &Hit| h.action == Device(Part::Row);
        if self.hits.iter().filter(inside).any(row) {
            let d = if across.abs() > up.abs() { across } else { -up };
            if d != 0. {
                self.device_scroll(d.signum() as i32);
            }
            return Some(Ok(()));
        }
        if !self.device_open() {
            return None;
        }
        let d = up.signum();
        match top {
            Device(Part::Handle(i)) if up != 0. => {
                self.device_choose(i);
                Some(self.device_nudge(i, 0., 0., d * 0.02))
            }
            Tool(i) if up != 0. && i >= FIXED => Some(self.adjust(i, d as i32)),
            Device(_) => Some(Ok(())),
            _ => None,
        }
    }

    // ------------------------------------------------------------- keyboard

    fn device_nudge(&mut self, i: usize, across: f32, up: f32, wide: f32) -> Result<()> {
        self.device_ready(true)?;
        let shown = self.viewer.shown.first();
        let h = shown.and_then(|s| s.handles.get(i)).copied();
        let h = h.context("Nothing to move on this graph")?;
        let specs = shown.map(|s| s.module.kind.specs()).unwrap_or_default();
        let x = h
            .across
            .filter(|_| across != 0.)
            .map(|n| specs[n].value(specs[n].norm(h.x) + across));
        // A pad goes from zero to one, the others are in decibels.
        let pad = shown.is_some_and(|s| matches!(s.picture, Picture::Pad { .. }));
        let up = if pad { up * 0.02 } else { up };
        let y = (up != 0.).then_some(h.y + up);
        let base = self.now.clone();
        self.device_place(&h, (x, y), wide, Hold::Brief)?;
        let (place, way) = (self.sound_place(), self.sound_way());
        let of = |s| sound_of(s, place, way);
        if of(&base.session) != of(&self.now.session) {
            self.commit(base);
            self.rebuild()?;
        }
        let mut p = self.sound_patch().context("Select a track")?.clone();
        let at = self.sound.focus(&p).module;
        if let Some(at) = at {
            self.device_follow(&mut p, at);
        }
        if let Some(m) = at.and_then(|i| p.module(i)) {
            let all = [h.across, h.up, h.wide].into_iter().flatten();
            let text: Vec<_> = all
                .map(|n| format!("{} {}", specs[n].name, specs[n].show(m.params[n])))
                .collect();
            self.status = text.join("   •   ");
        }
        Ok(())
    }
    /// The point of the graph that the keys move.
    pub(in crate::studio) fn device_point(&self) -> Option<usize> {
        let s = self
            .viewer
            .shown
            .first()
            .filter(|s| !s.handles.is_empty())?;
        if s.module.kind == Kind::EqPlus {
            return Some(self.sound.set.min(s.handles.len() - 1));
        }
        let param = Some(self.sound.param);
        let of = |h: &Handle| h.across == param || h.up == param;
        Some(s.handles.iter().position(of).unwrap_or(0))
    }
    /// Whether a graph with points is what the keys work on.
    pub(in crate::studio) fn device_ready_for_keys(&self) -> bool {
        self.device_open() && self.device_point().is_some()
    }
    /// One key of the page, or of the row on the Devices tab.
    pub(in crate::studio) fn device_key(&mut self, k: Key) -> Result<()> {
        if let Some(why) = self.device_refusal(k) {
            anyhow::bail!(why);
        }
        let (now, count) = match (k, self.viewer.shown.first()) {
            (Key::Row(d), _) => {
                self.device_scroll(d);
                return Ok(());
            }
            (_, Some(s)) => (self.device_point().unwrap_or(0), s.handles.len()),
            _ => return Ok(()),
        };
        let size = |fine: bool| if fine { 0.2 } else { 1. };
        match k {
            Key::Point(d) => {
                let next = cycle(now, d, count);
                self.device_choose(next);
                self.status = format!("Point {} of {count}", next + 1);
                Ok(())
            }
            Key::Across(d, fine) => self.device_nudge(now, 0.01 * d as f32 * size(fine), 0., 0.),
            Key::Up(d, fine) => self.device_nudge(now, 0., 0.5 * d as f32 * size(fine), 0.),
            Key::Wide(d, fine) => self.device_nudge(now, 0., 0., 0.02 * d as f32 * size(fine)),
            // Where the ear is most sensitive to a change.
            Key::Add => self.device_band(1000., 0.),
            Key::Row(_) => Ok(()),
        }
    }
    /// Why a key cannot do its work now.
    pub(in crate::studio) fn device_refusal(&self, k: Key) -> Option<&'static str> {
        if let Key::Row(_) = k {
            return None;
        }
        let Some(s) = self.viewer.shown.first().filter(|_| self.device_open()) else {
            return Some("Add a device first");
        };
        if k == Key::Add {
            if s.module.kind != Kind::EqPlus {
                return Some("Only the equalizer has bands to add");
            }
            if (0..eq::ALL).all(|b| eq::kind(&s.module.params, b) != 0) {
                return Some(FULL);
            }
        } else if s.handles.is_empty() {
            return Some("There is nothing to move on this graph");
        }
        if matches!(k, Key::Point(_)) {
            return None;
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        // Points write curves over a performance. A new band is an edit.
        let hand = self.armed() && k != Key::Add;
        (self.live.running && !hand).then_some(commands::LIVE)
    }
    /// What automating a part of the graph means: the level of a point, or
    /// whatever else it moves.
    pub(in crate::studio) fn device_param(&self, part: Part) -> Option<(Owner, Param)> {
        let Part::Handle(i) = part else {
            return None;
        };
        let s = self.viewer.shown.first().filter(|_| self.device_open())?;
        let h = s.handles.get(i)?;
        let n = h.up.or(h.across)?;
        Some((
            self.sound_owner(),
            address(&s.module, n).under(self.sound_way()),
        ))
    }
    /// The parameter of the point that the keys move.
    pub(in crate::studio) fn device_focus(&self) -> Option<(Owner, Param)> {
        self.device_param(Part::Handle(self.device_point()?))
    }

    // -------------------------------------------------------- impulse files

    /// List files for the convolver on the page.
    pub(super) fn impulse_browse(&mut self) -> Result<()> {
        self.device_ready(false)?;
        let p = self.sound_patch().context("Select a track")?;
        let m = self.sound.focus(p).module.and_then(|i| p.module(i));
        let m = m.context("Add a device first")?;
        ensure!(m.kind == Kind::Convolver, "Only a convolver takes a file");
        self.viewer.wanted = Some((self.sound_place(), self.sound_way(), m.id));
        self.browse(home()?)?;
        self.status = "Choose an audio file for the convolver, up to ten seconds of it".into();
        Ok(())
    }
    /// An audio file that was meant for a convolver: chosen from its list, or
    /// dropped while it is on the page. False for all others.
    pub(crate) fn impulse_drop(&mut self, path: &Path) -> Result<bool> {
        let sound = |e: &std::ffi::OsStr| {
            let e = e.to_string_lossy().to_ascii_lowercase();
            !matches!(e.as_str(), "tcs" | "mid" | "midi" | "dawproject" | "als")
        };
        if !path.extension().is_some_and(sound) {
            return Ok(false);
        }
        let listed = self.viewer.wanted.filter(|_| self.panel.browser.is_some());
        let open = || {
            let p = self.sound_patch()?;
            let m = p.module(self.sound.focus(p).module?)?;
            (m.kind == Kind::Convolver).then_some((self.sound_place(), self.sound_way(), m.id))
        };
        let Some((place, way, id)) = listed.or_else(|| self.device_open().then(open).flatten())
        else {
            return Ok(false);
        };
        self.device_ready(false)?;
        let file = session::import_space(path)?;
        let ways = if file.four() { ", four channels" } else { "" };
        let seconds = file.frames() as f64 / RATE as f64;
        // The file list has taken the place of the page meanwhile.
        let bus = match place {
            Place::Bus(i) => Some(self.now.session.routing.buses[i].id),
            Place::Track(_) => None,
        };
        self.panel.browser = None;
        self.action(Action::Tab(Tab::Tools(6)))?;
        self.sound.bus = bus;
        ensure!(
            (self.sound_place(), self.sound_way()) == (place, way),
            "Another track was selected"
        );
        let mut p = self.sound_patch().context("Select a track")?.clone();
        let at = p.index_of(id).context("The convolver is gone")?;
        let m = p.module_mut(at).unwrap();
        m.params[1] = impulse::FILE as f32;
        m.params[impulse::SPACE] = 0.;
        m.impulse = Some(file);
        self.sound_apply(p)?;
        self.viewer.wanted = None;
        self.open_device(at)?;
        self.sound.bus = bus;
        self.status = format!("Impulse loaded, {seconds:.2} s{ways}, stored with the project");
        Ok(true)
    }
}
/// Whether two sessions would render the same.
pub(in crate::studio) fn unchanged(a: &Session, b: &Session) -> bool {
    let lane = |l: &session::Lane| session::Lane {
        // Names never reach the engine.
        name: String::new(),
        ..l.clone()
    };
    a.time_same(b)
        && a.quantum == b.quantum
        && a.cycle == b.cycle
        && (a.master, a.bus_gain, &a.extra_groups) == (b.master, b.bus_gain, &b.extra_groups)
        && (&a.routing, &a.play, &a.launcher) == (&b.routing, &b.play, &b.launcher)
        && a.globals == b.globals
        && a.tracks
            .iter()
            .zip(&b.tracks)
            .all(|(a, b)| a.same_audio(b) && lane(&a.lane) == lane(&b.lane))
}
