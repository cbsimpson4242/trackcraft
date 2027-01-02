// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of modulators under every page of devices and tracks, the mode that
//! assigns them to knobs, and the page with their settings and routes.
//!
//! The row shows the modulators of one home: the device of the page, or
//! whatever was chosen in its place. While one of them is being assigned, a
//! drag on any knob, or the keys, set how far it moves that knob.
use super::{
    commands::{LIVE, NO_TRACKS, TAKING},
    midi::instrument::waves::{self, Goal},
    *,
};
#[cfg(test)]
use crate::audio::modulation::STEP_HEAD;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        modulation::{
            self as model, kernel,
            kinds::{KNOBS, OUTS},
            Home, Input, Kind, Modulator, Modulators,
        },
        routing::{self, Key as Side},
        wavetable::Own,
    },
    bridge::Tool,
    theme::*,
};
use envelope::Hold;
use nest::tree::Item;
use session::{listening::Who as Listening, rig::Way as Path, LiveMidi};
use std::collections::VecDeque;

#[path = "modulation_later.rs"]
mod later;
#[path = "modulation_reach.rs"]
mod reach;
#[cfg(test)]
#[path = "modulation_later_tests.rs"]
mod later_tests;
#[cfg(test)]
#[path = "modulation_tests.rs"]
mod tests;
pub use later::{forecast, formed, stacked};

/// The tool page with everything about one modulator.
pub const PAGE: usize = 12;
/// Height of the row under a page.
pub const STRIP: f32 = 30.;
/// Headings of the page's cards.
const ONE: &str = "Modulator";
const SET: &str = "Settings";
const MORE: &str = "More settings";
const ROUTE: &str = "Route";
/// Most settings in one card.
const CARD: usize = 6;
/// Amount that a click or a key adds, and a small one.
const STEP: f32 = 0.05;
const FINE: f32 = 0.01;
/// Outputs that are kept for the pictures that show the past.
const TRAIL: usize = 240;
/// A colour for each modulator, by its identity.
const HUES: [u32; 8] = [
    SWAY_1, SWAY_2, SWAY_3, SWAY_4, SWAY_5, SWAY_6, SWAY_7, SWAY_8,
];
pub fn hue(id: u16) -> u32 {
    HUES[id.wrapping_sub(1) as usize % HUES.len()]
}

/// Parts of the row and of the page that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Whose modulators are shown.
    Home,
    /// One of them, and the handle that assigns it.
    Chip(u16),
    Handle(u16),
    /// More of them than fit.
    Scroll(i32),
    Add,
    Kind,
    Open,
    /// The picture on the page.
    Picture,
    /// A route in the list: its name, its amount, its switch and its end.
    Line(u16),
    Amount(u16),
    Switch(u16),
    Drop(u16),
    /// The amount of one step for what a route moves.
    Cell(u16, u8),
    /// A setting on the card of a sound device: its place in the sound, and
    /// which of its settings.
    Card(u8, u8),
}
/// What the keys do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Assign,
    /// Leave assigning.
    Leave,
    /// To another knob while assigning.
    Target(i32),
    /// More or less of it, or a little.
    Amount(i32, bool),
    /// Take the chosen knob's route away.
    Unassign,
    Next(i32),
    Home(i32),
    Add,
    Remove,
    Move(i32),
    Kind(i32),
    Power,
    /// The next of the values it gives.
    Output,
    /// Add a point to a drawn curve, or take the chosen one away.
    Point(bool),
}

/// The action that a button of the row stands for.
pub fn action_of(part: Part) -> Option<&'static str> {
    Some(match part {
        Part::Home => "modulator.home-next",
        Part::Handle(_) => "modulator.assign",
        Part::Add => "modulator.add",
        Part::Kind => "modulator.kind-next",
        Part::Open => "go.modulators",
        _ => return None,
    })
}

/// What a knob shows of its modulation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    /// Where the knob or its curve is, 0 to 1.
    pub value: f32,
    /// Where it comes out by the curves that are laid over it.
    pub lands: Option<f32>,
    pub ways: Vec<Way>,
    /// The colour of the modulator that can be assigned to it now.
    pub open: Option<u32>,
    /// The keys work on this one.
    pub focus: bool,
}
impl Mark {
    /// Where modulators find it.
    pub fn from(&self) -> f32 {
        self.lands.unwrap_or(self.value)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub hue: u32,
    pub amount: f32,
    /// It moves to both sides of the knob.
    pub both: bool,
    pub on: bool,
    /// How far it moves the knob now.
    pub live: f32,
    /// It is the one being assigned.
    pub chosen: bool,
}
/// A modulator in the row.
pub struct Chip {
    pub id: u16,
    pub title: String,
    pub on: bool,
    pub chosen: bool,
    pub assigning: bool,
    pub both: bool,
    pub live: f32,
}
/// A route on the page.
pub struct Line {
    pub id: u16,
    pub name: String,
    pub amount: f32,
    pub on: bool,
    /// The parameter is gone.
    pub stale: bool,
    pub chosen: bool,
    /// Which value of a modulator with several it uses.
    pub output: Option<&'static str>,
    /// Whether the setting follows a sound on every frame.
    pub quick: Option<bool>,
    /// Whether it goes on around the ends of a setting where these meet.
    pub around: Option<bool>,
    /// Whether it takes a share of a level instead of adding to it.
    pub down: Option<bool>,
    /// Whether the device eases towards it, if it can.
    pub gently: Option<bool>,
}

/// Something on a keyboard that has a position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wheel {
    port: String,
    /// A controller, bend or pressure, as the first setting of the MIDI
    /// modulator has them, and which controller.
    source: u8,
    number: u8,
    channel: u8,
}
enum Grab {
    /// How far a modulator moves a parameter.
    Amount {
        id: u16,
        output: u8,
        param: Param,
        base: Revision,
        from: (f32, f32),
        start: f32,
        changed: bool,
    },
    Picture {
        hit: Hit,
        base: Revision,
        changed: bool,
        /// Where a bend began, and what it was.
        bend: Option<(f32, f32)>,
    },
}
#[derive(Default)]
pub struct Rig {
    /// Where the row was looked at, with the home its page suggests.
    place: Option<(Tab, Option<Owner>, Path, usize)>,
    /// Another home, chosen by hand, by its place in the list.
    home: Option<usize>,
    /// The bus that the page of modulators is for.
    bus: Option<u16>,
    id: u16,
    output: u8,
    route: u16,
    /// The step, stage, point or corner that the page's controls set.
    step: usize,
    /// First modulator in view, which the drawing finds out, unless the row
    /// was moved by hand.
    first: std::cell::Cell<usize>,
    moved: bool,
    pub assign: bool,
    /// The chain whose modulator that is, while its page may be left for those
    /// of chains further in.
    at: Path,
    /// The knob that the keys work on where a page has no list of controls.
    spot: Option<Param>,
    grab: Option<Grab>,
    live: Vec<[f32; OUTS]>,
    trail: VecDeque<f32>,
    /// The last positions of controllers, bend and pressure, by port. They
    /// belong to the keyboards and not to a project.
    pub(super) wheels: Vec<(Wheel, f32)>,
}

fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
fn percent(v: f32) -> String {
    format!("{:+.0}%", v * 100. + 0.)
}
/// The settings on the page: card, label, and the setting if it is one. Those
/// that repeat are shown one at a time.
fn shown(m: &Modulator, step: usize) -> Vec<(&'static str, Option<usize>)> {
    let specs = m.kind.specs();
    let rows = m.rows();
    let sets = [m.kind.rows(), m.kind.points()];
    let once = |i: &usize| {
        if later::goes_on(m.kind, *i) {
            return false;
        }
        let mut sets = sets.iter().flatten();
        sets.all(|r| *i < r.head || *i >= r.head + r.most * r.each)
    };
    let feeds = m.kind.feeds().iter();
    let mut out: Vec<_> = feeds.map(|name| (*name, None)).collect();
    let all = (0..specs.len()).filter(once);
    out.extend(all.map(|i| (specs[i].name, Some(i))));
    match m.kind {
        Kind::Follower | Kind::Signal => out.insert(1, ("Source", None)),
        Kind::Cue => out.insert(0, ("Track", None)),
        Kind::Midi => out.insert(2, ("Port", None)),
        Kind::Global => out.insert(1, ("Position", None)),
        Kind::Key => out.push(("Begin with", None)),
        Kind::Formula => out.push(("All numbers", None)),
        Kind::Scan => out.extend([("Own table", None), ("Load table", None)]),
        _ => {}
    }
    if let Some(r) = rows {
        if m.drawn() {
            out.push(("Add point or remove", None));
        }
        out.push((r.one, None));
        let at = r.head + step.min(r.most - 1) * r.each;
        let labels = r.labels.iter().enumerate();
        out.extend(labels.map(|(i, label)| (*label, Some(at + i))));
    }
    out
}
/// The card of setting `i` out of `n`.
fn card(i: usize, n: usize) -> &'static str {
    if n <= CARD || i < n.div_ceil(2) {
        SET
    } else {
        MORE
    }
}
const ABOUT: [(&str, &str); 43] = [
    ("Shape", "What the LFO draws in each cycle"),
    (
        "Clock",
        "Run at a rate in hertz, or at a length in the song's time",
    ),
    ("Rate", "How often it repeats when it runs in hertz"),
    (
        "Length",
        "Note length of one cycle or step, with dotted and triplet ones",
    ),
    ("Phase", "Where in its cycle it begins"),
    ("Width", "How much of a square's cycle is up"),
    (
        "Range",
        "Move to both sides of the knob, or away from it only",
    ),
    ("Start", "Follow the song, or start again with every note"),
    (
        "Fade in",
        "Time it takes to reach its full depth after a note",
    ),
    (
        "Attack",
        "Time to rise after a key goes down, or to follow a louder sound",
    ),
    ("Hold", "Time it stays up before it falls"),
    ("Decay", "Time to fall to the sustain level"),
    ("Sustain", "Level while the key is held"),
    (
        "Release",
        "Time to fall after the key comes up, or when the sound gets softer",
    ),
    ("Attack bend", "Rise quickly first, or slowly first"),
    ("Fall bend", "Fall quickly first, or slowly first"),
    ("Stages", "How many stages the envelope has"),
    ("Start level", "Where the first stage begins"),
    (
        "Loop",
        "Repeat some stages while the key is held, or always",
    ),
    ("Loop from", "First stage of the loop"),
    ("Loop to", "Last stage of the loop"),
    (
        "Key up",
        "Fall when the key comes up, or play on to the end",
    ),
    ("Release bend", "Fall quickly first, or slowly first"),
    ("Stage", "The stage that the next three controls set"),
    (
        "Time",
        "How long this stage takes, or how slowly the maths follow",
    ),
    ("Level", "Where this stage or step is"),
    ("Bend", "Go quickly first in this stage, or slowly first"),
    ("Steps", "How many steps there are"),
    ("Glide", "Part of each step that is spent on the way there"),
    ("Direction", "Order in which the steps are played"),
    ("Step", "The step that Level sets"),
    ("Smooth", "How slowly it goes from one value to the next"),
    ("Seed", "Choose other random numbers"),
    (
        "Listen to",
        "The sound of this device, or that of another track",
    ),
    ("Track", "The track that is listened to"),
    (
        "Source",
        "The track, bus or input that is listened to, from a list with a search",
    ),
    (
        "Port",
        "The MIDI port it listens to, or every one that is open",
    ),
    ("Gain", "Sensitivity of the follower"),
    (
        "Value",
        "The knob itself. Turn it, automate it or learn a controller",
    ),
    ("State", "The button itself"),
    ("Operation", "What is made of the two movements"),
    ("First", "The first movement that is taken in"),
    ("Second", "The second movement that is taken in"),
];
/// Every heading and label the page can show for a setting, with what a right
/// click does and what the setting is for.
pub fn settings() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str, &'static str, &'static str)> = vec![];
    for (kind, m) in later::settled() {
        let all = shown(&m, 0);
        let n = all.len();
        for (i, (label, param)) in all.into_iter().enumerate() {
            let group = card(i, n);
            if out.iter().any(|x| (x.0, x.1) == (group, label)) {
                continue;
            }
            let steps = param.is_none_or(|i| kind.specs()[i].steps() > 0);
            let right = if steps { "goes back one" } else { "" };
            let mut known = ABOUT.iter().chain(later::ABOUT);
            let about = known.find(|a| a.0 == label);
            let about = about.map_or(kind.about(), |a| a.1);
            out.push((group, label, right, about));
        }
    }
    out
}

impl Rig {
    /// The ring around a knob is held.
    pub(super) fn turns(&self) -> bool {
        matches!(self.grab, Some(Grab::Amount { .. }))
    }
}

impl Studio {
    // ------------------------------------------------------------- the place

    /// The row is shown under this page.
    pub fn sway_strip(&self) -> bool {
        use super::control::pages::Kind as Control;
        let page = match self.tab {
            _ if self.layout.mixing() => true,
            Tab::Devices | Tab::Mixer => true,
            Tab::Notes => false,
            // Ports and mappings are not about a device.
            Tab::Tools(3) => !matches!(
                self.control_page(),
                Some(Control::Ports | Control::Mappings | Control::Controllers | Control::Network)
            ),
            Tab::Tools(k) => matches!(k, 5 | 6 | 11 | PAGE),
        };
        let plain = self.panel.browser.is_none();
        page && plain && !self.patch.full && !self.now.session.tracks.is_empty()
    }
    /// The track or bus whose modulators are shown.
    pub(super) fn sway_owner(&self) -> Option<Owner> {
        let s = &self.now.session;
        s.tracks.get(self.now.track)?;
        let track = Owner::Track(self.now.track);
        if self.mixer_shown() {
            return self.mixer_owner();
        }
        Some(match self.tab {
            Tab::Tools(6) => self.sound_owner(),
            Tab::Tools(5) if self.routes => self.routing_owner().unwrap_or(track),
            Tab::Tools(PAGE) => {
                let known = |id: &u16| *id == 0 || s.routing.bus(*id).is_some();
                let bus = self.sway.bus.filter(known);
                bus.map_or(track, Owner::Bus)
            }
            _ => track,
        })
    }
    /// The chain of that track whose modulators are shown. Their routes name
    /// what is in this chain, as do the settings that the keys go through.
    pub(super) fn sway_way(&self) -> Path {
        match self.sway_owner() {
            Some(Owner::Track(_)) if !self.mixer_shown() => match self.sway.assign {
                true => self.sway.at,
                // An instrument container belongs to the chain that it is in.
                false => match self.container().filter(|_| self.container_open()) {
                    Some((way, ..)) => way,
                    None => self.way(),
                },
            },
            _ => Path::default(),
        }
    }
    /// What the chain on show calls a setting, if it is in there.
    fn sway_inner(&self, owner: Owner, param: &Param) -> Option<Param> {
        let mine = self.sway_owner() == Some(owner);
        param.past(self.sway_way()).filter(|_| mine).map(|p| p.into_owned())
    }
    fn sway_all(&self) -> Option<&Modulators> {
        model::all_in(&self.now.session, self.sway_owner()?, self.sway_way())
    }
    fn sway_homes(&self) -> Vec<(Home, String)> {
        let owner = self.sway_owner();
        let way = self.sway_way();
        owner.map_or(vec![], |o| model::homes_in(&self.now.session, o, way))
    }
    /// The home that the page is about.
    fn sway_suggested(&self, homes: &[(Home, String)]) -> usize {
        let find = |f: &dyn Fn(&Home) -> bool| homes.iter().position(|h| f(&h.0));
        let notes = |k: usize| {
            let all = homes.iter().enumerate();
            let mut notes = all.filter(|(_, h)| matches!(h.0, Home::Notes(_)));
            notes.nth(k).map(|x| x.0)
        };
        let found = match self.tab {
            Tab::Tools(6) if self.hosted_open() => {
                let home = self.hosted_home();
                home.and_then(|home| find(&|h| *h == home))
            }
            Tab::Tools(6) => {
                let m = self.sound_at().1.map(|m| m.id);
                m.and_then(|id| find(&|h| *h == Home::Module(id)))
            }
            Tab::Tools(3) if self.container_open() => find(&|h| *h == Home::Rig),
            // The one that was chosen in the list of devices.
            Tab::Devices => match self.tree_cursor() {
                Some(Item::Module(id) | Item::Chain(id, _)) => find(&|h| *h == Home::Module(id)),
                Some(Item::Notes(id)) => {
                    let l = self.lane();
                    let at = l.and_then(|l| nest::tree::note_at(l, id));
                    at.and_then(notes)
                }
                Some(Item::Rig) => find(&|h| *h == Home::Rig),
                Some(Item::Instrument) => find(&|h| *h == Home::Instrument),
                Some(Item::Plugin) => find(&|h| *h == Home::Plugin),
                Some(Item::Patch) => find(&|h| *h == Home::Patch),
                _ => None,
            },
            Tab::Tools(3) => match self.fx_at() {
                Some(k) => notes(k),
                None => find(&|h| *h == Home::Instrument),
            },
            Tab::Tools(5) if !self.routes => find(&|h| *h == Home::Plugin),
            Tab::Tools(11) => match self.patch_home() {
                super::patch::Home::Track => find(&|h| *h == Home::Patch),
                super::patch::Home::Notes(k) => notes(k),
            },
            _ => None,
        };
        found.unwrap_or(0)
    }
    /// The home on show, by its place in the list.
    fn sway_home(&self, homes: &[(Home, String)]) -> usize {
        let chosen = self.sway.home.filter(|i| *i < homes.len());
        chosen.unwrap_or_else(|| self.sway_suggested(homes))
    }
    /// The device that the page is about.
    pub(super) fn sway_subject(&self) -> Option<Home> {
        let homes = self.sway_homes();
        let at = self.sway_home(&homes);
        homes.into_iter().nth(at).map(|h| h.0)
    }
    /// The modulators of that home, with those whose device is gone on the
    /// page of the track.
    fn sway_row(&self) -> Vec<u16> {
        let homes = self.sway_homes();
        let Some((home, _)) = homes.get(self.sway_home(&homes)) else {
            return vec![];
        };
        let known = |h: &Home| homes.iter().any(|x| x.0 == *h);
        let mine = |m: &&Modulator| {
            m.home == *home && *home != Home::Notes(0) || *home == Home::Track && !known(&m.home)
        };
        let all = self.sway_all();
        all.map_or(vec![], |all| {
            all.list.iter().filter(mine).map(|m| m.id).collect()
        })
    }
    /// The chosen modulator, or the first one of the row.
    fn sway_id(&self) -> Option<u16> {
        let row = self.sway_row();
        let now = row.iter().find(|id| **id == self.sway.id);
        now.or(row.first()).copied()
    }
    pub fn sway_chosen(&self) -> Option<&Modulator> {
        self.sway_all()?.get(self.sway_id()?)
    }
    fn sway_route(&self) -> Option<u16> {
        let routes = &self.sway_chosen()?.routes;
        let now = routes.iter().find(|r| r.id == self.sway.route);
        now.or(routes.first()).map(|r| r.id)
    }
    /// The value of a pad that is assigned next.
    fn sway_output(&self) -> u8 {
        if self.sway_chosen().is_some_and(|m| m.kind == Kind::Sets) {
            // Amounts are given to the step on show.
            return self.sway_at() as u8;
        }
        let outputs = self.sway_chosen().map_or(1, |m| m.kind.outputs().len());
        self.sway.output.min(outputs as u8 - 1)
    }
    fn sway_title(&self, id: u16) -> String {
        self.sway_all().map_or(String::new(), |all| all.title(id))
    }
    fn sway_live(&self, id: u16, output: u8) -> f32 {
        let at = self.sway_all().and_then(|all| all.index(id));
        let live = at.and_then(|i| self.sway.live.get(i));
        live.map_or(0., |v| v[(output as usize).min(OUTS - 1)])
    }
    /// What stands for all that a modulator gives now. Of steps with amounts
    /// that is the one that counts most.
    fn sway_most(&self, id: u16) -> f32 {
        let kind = self.sway_all().and_then(|all| Some(all.get(id)?.kind));
        if kind != Some(Kind::Sets) {
            return self.sway_live(id, 0);
        }
        let all = (0..OUTS as u8).map(|o| self.sway_live(id, o));
        all.fold(0., |a, b| if b.abs() > a.abs() { b } else { a })
    }

    // --------------------------------------------------------- what is drawn

    /// Name of the home on show.
    pub fn sway_name(&self) -> String {
        let homes = self.sway_homes();
        let at = self.sway_home(&homes);
        homes.into_iter().nth(at).map_or(String::new(), |h| h.1)
    }
    /// The first one in view, if the row was moved by hand.
    pub fn sway_first(&self) -> Option<usize> {
        self.sway.moved.then(|| self.sway.first.get())
    }
    pub fn sway_begins(&self, first: usize) {
        self.sway.first.set(first);
    }
    /// Something that only an older release shows moves the sound here.
    pub fn sway_older(&self) -> bool {
        self.sway_owner().is_some_and(|o| self.now.session.has_sheet(o, self.sway_way()))
    }
    pub fn sway_chips(&self) -> Vec<Chip> {
        let Some(all) = self.sway_all() else {
            return vec![];
        };
        let chosen = self.sway_id();
        let row = self.sway_row().into_iter();
        row.filter_map(|id| {
            let m = all.get(id)?;
            Some(Chip {
                id,
                title: all.title(id),
                on: m.on,
                chosen: chosen == Some(id),
                assigning: self.sway.assign && chosen == Some(id),
                both: m.both(),
                live: self.sway_most(id),
            })
        })
        .collect()
    }
    pub fn sway_lines(&self) -> Vec<Line> {
        let (Some(m), Some(owner)) = (self.sway_chosen(), self.sway_owner()) else {
            return vec![];
        };
        let chosen = self.sway_route();
        let outputs = m.kind.outputs();
        let line = |r: &model::Route| {
            let to = r.to.clone().under(self.sway_way());
            let info = auto::info(&self.now.session, owner, &to);
            Line {
                id: r.id,
                stale: info.is_none(),
                name: info.map_or_else(|| r.label.clone(), |i| i.label()),
                amount: r.amount,
                on: r.on,
                chosen: chosen == Some(r.id),
                output: (outputs.len() > 1).then(|| outputs[r.output as usize % outputs.len()]),
                quick: self.sway_quick(m, &r.to).map(|q| q && !r.around),
                around: model::round::meets(&r.to).then_some(r.around),
                down: model::fine::meets(m.kind, &r.to).then_some(r.down),
                gently: model::eased::meets(&r.to).then_some(r.eased),
            }
        };
        m.routes.iter().map(line).collect()
    }
    /// The last outputs of the chosen modulator, oldest first.
    pub fn sway_trail(&self) -> impl Iterator<Item = f32> + '_ {
        self.sway.trail.iter().copied()
    }
    pub fn sway_now(&self) -> [f32; 2] {
        let id = self.sway_id().unwrap_or(0);
        [self.sway_most(id), self.sway_live(id, 1)]
    }
    /// Everything the chosen modulator gives now.
    pub fn sway_outs(&self) -> [f32; OUTS] {
        let id = self.sway_id().unwrap_or(0);
        std::array::from_fn(|o| self.sway_live(id, o as u8))
    }
    /// The step or stage that the page's controls set.
    pub fn sway_at(&self) -> usize {
        match self.sway_chosen().map(Modulator::used) {
            None | Some(0) => usize::MAX,
            Some(n) => self.sway.step.min(n - 1),
        }
    }
    /// What a control shows of its modulation, if there is anything.
    pub fn sway_mark(&self, a: Action) -> Option<Mark> {
        let (owner, param) = self.sway_control(a)?;
        if !self.sway_strip() {
            return self.laid_mark(owner, &param);
        }
        let focus = match a {
            Tool(i) if !self.panel.tools.is_empty() => self.panel.focus == Some(i),
            _ => self.sway.spot.is_some() && self.sway.spot == self.sway_inner(owner, &param),
        };
        self.sway_mark_of(owner, &param, focus)
    }
    /// The same for a setting of a node on the patch canvas.
    pub fn sway_node(&self, node: u16, param: usize) -> Option<Mark> {
        let (owner, param) = self.patch_address(node, param as u8)?;
        if !self.sway_strip() {
            return self.laid_mark(owner, &param);
        }
        let focus = self.sway.spot.is_some() && self.sway.spot == self.sway_inner(owner, &param);
        self.sway_mark_of(owner, &param, focus)
    }
    /// Without modulators on show, only what other curves come to is marked.
    fn laid_mark(&self, owner: Owner, param: &Param) -> Option<Mark> {
        let value = self.curve_now(owner, param);
        let value = value.or_else(|| auto::read(&self.now.session, owner, param))?;
        Some(Mark {
            value,
            lands: Some(self.strand_lands(owner, param, value)?),
            ..Mark::default()
        })
    }
    fn sway_mark_of(&self, owner: Owner, param: &Param, focus: bool) -> Option<Mark> {
        let s = &self.now.session;
        model::all(s, owner)?;
        let chosen = self.sway_id();
        let own = self.sway_owner() == Some(owner);
        let inner = self.sway_inner(owner, param);
        // Those of the track, and of every chain on the way to it.
        let mut ways: Vec<Way> = vec![];
        let mut level = Some((Path::default(), param));
        while let Some((at, p)) = level {
            let mine = own && at == self.sway_way();
            let way = |(m, r): (&Modulator, &model::Route)| {
                let on = m.on && r.on;
                let live = if mine {
                    self.sway_live(m.id, r.output)
                } else {
                    0.
                };
                let this = mine && chosen == Some(m.id) && r.output == self.sway_output();
                Way {
                    hue: hue(m.id),
                    amount: r.amount,
                    both: m.both(),
                    on,
                    live: if on { live * r.amount } else { 0. },
                    chosen: self.sway.assign && this,
                }
            };
            let all = model::all_in(s, owner, at).into_iter();
            ways.extend(all.flat_map(|all| all.reaching(p)).map(way));
            level = match p {
                Param::Within { cell, param } => Some((at.then(*cell), &**param)),
                _ => None,
            };
        }
        // Curves of notes and events, which the engine has behind the others.
        if let Owner::Track(i) = owner {
            let moved = self.carried_moved(i);
            if let Some(k) = moved.iter().position(|m| m.0 == *param) {
                let mine = own && self.sway_way() == Path::default();
                let first = model::all(s, owner).map_or(0, |all| all.list.len());
                let live = self.sway.live.get(first + k).filter(|_| mine);
                ways.push(Way {
                    hue: crate::theme::CARRIED,
                    amount: moved[k].1,
                    both: true,
                    on: true,
                    live: live.map_or(0., |v| v[0]),
                    chosen: false,
                });
            }
        }
        let mine = inner.is_some();
        let open = inner.filter(|p| self.sway.assign && self.sway_refused(owner, p).is_none());
        let open = open.and_then(|_| chosen.map(hue));
        if ways.is_empty() && open.is_none() {
            return self.laid_mark(owner, param);
        }
        let value = self
            .curve_now(owner, param)
            .or_else(|| auto::read(s, owner, param))?;
        Some(Mark {
            value,
            lands: self.strand_lands(owner, param, value),
            ways,
            open,
            // The same knob of another strip is another knob.
            focus: self.sway.assign && focus && mine,
        })
    }
    /// The parameter behind a control that a modulator can move. A button that
    /// puts one back is not such a control.
    fn sway_control(&self, a: Action) -> Option<(Owner, Param)> {
        let (owner, param) = self.sway_address(a)?;
        Some((owner, self.sway_inner(owner, &param)?))
    }
    pub(super) fn sway_address(&self, a: Action) -> Option<(Owner, Param)> {
        if let Tool(i) = a {
            let label = self.panel.tools.get(i).map(|t| t.label.as_str());
            if label == Some("Reset") {
                return None;
            }
        }
        if let Action::Sampler(part) = a {
            return self.more_param(part);
        }
        self.parameter(a)
    }
    /// Why the chosen modulator cannot move a parameter.
    fn sway_refused(&self, owner: Owner, param: &Param) -> Option<&'static str> {
        let own = self.sway_id();
        if matches!(param, Param::Modulator { modulator, .. } if Some(*modulator) == own) {
            return Some("A modulator cannot move itself");
        }
        model::refusal(
            &self.now.session,
            owner,
            &param.clone().under(self.sway_way()),
        )
    }

    // ---------------------------------------------------------- keeping pace

    /// Follow the page, and read what the modulators give.
    pub(super) fn sway_tick(&mut self) {
        let owner = self.sway_owner().filter(|_| self.sway_strip());
        let homes = self.sway_homes();
        let place = (
            self.tab,
            owner,
            self.sway_way(),
            self.sway_suggested(&homes),
        );
        if self.sway.place != Some(place) {
            // The page of modulators stays with what it was opened for.
            let old = self.sway.place.replace(place);
            let page = Tab::Tools(PAGE);
            let entered = self.tab == page && old.is_some_and(|o| o.0 != page);
            if !entered {
                let same = old.is_some_and(|o| (o.1, o.2) == (owner, place.2) && self.tab == page);
                if !same {
                    self.sway.home = None;
                }
            }
            // The knobs of another page.
            self.sway.spot = None;
            self.sway.moved = false;
        }
        // Knobs that take part are on the page, so its keys have to be, too.
        let away = self.arrange.focus || self.inspector.focus;
        if away || owner.is_none() || self.sway_id().is_none() {
            self.sway.assign = false;
        }
        let count = self.sway_all().map_or(0, |all| all.list.len());
        let count = match owner {
            Some(Owner::Track(i)) => count + self.carried_moved(i).len(),
            _ => count,
        };
        let Some((play, owner)) = self.handplay.sounding(&self.play).zip(owner) else {
            self.sway.live.clear();
            self.sway.trail.clear();
            return;
        };
        let scope = play.scope();
        scope.watch(owner, self.sway_way());
        self.sway.live = (0..count).map(|i| scope.all(i)).collect();
        let now = self.sway_now()[0];
        let trail = &mut self.sway.trail;
        if trail.len() == TRAIL {
            trail.pop_front();
        }
        trail.push_back(now);
    }
    /// While playing, hand over settings and amounts without building the
    /// graph again. True if that was all there was to do.
    pub(super) fn sway_sync(&mut self) -> bool {
        let (Some(play), Some(base)) = (&self.play, &self.live.base) else {
            return false;
        };
        let new = &self.now.session;
        if play.done()
            || base.tracks.len() != new.tracks.len()
            || base.routing.buses.len() != new.routing.buses.len()
        {
            return false;
        }
        let mut work = vec![];
        let mut plain = new.clone();
        let tracks = (0..new.tracks.len()).map(Owner::Track);
        let buses = new.routing.buses.iter().map(|b| Owner::Bus(b.id));
        for owner in tracks.chain(buses).chain([Owner::PROJECT]) {
            if alike(base, new, owner) {
                continue;
            }
            let Some(changes) = Playback::changes(base, new, owner) else {
                return false;
            };
            // Every chain is still there.
            for way in ways(base, owner) {
                let old = model::all_in(base, owner, way).cloned();
                let to = model::all_mut_in(&mut plain, owner, way);
                if let Some((to, old)) = to.zip(old) {
                    *to = old;
                }
            }
            work.extend(changes.into_iter().map(|c| (owner, c)));
        }
        let moved = !same(&plain, new);
        // Knobs of the project are handed over as well, unless curves came or
        // went.
        let turned = base.globals != new.globals && base.globals.curves == new.globals.curves;
        if turned {
            plain.globals = base.globals.clone();
        }
        let moved = moved || turned;
        if !moved || !device::unchanged(base, &plain) {
            return false;
        }
        for (owner, (param, v)) in work {
            play.tweak_modulator(owner, &param, v);
        }
        for k in (0..KNOBS).filter(|_| turned) {
            let param = Param::Global(k as u8);
            play.tweak_modulator(Owner::PROJECT, &param, new.globals.value(k));
        }
        self.live.base = Some(self.now.session.clone());
        true
    }
    /// A graph that has just been prepared does not know where the wheels are.
    pub(super) fn sway_hold(&self) {
        let Some(play) = self.handplay.sounding(&self.play) else { return };
        for (owner, way, m) in self.sway_wheels() {
            let at = self.sway.wheels.iter().rev();
            if let Some((_, v)) = at.clone().find(|w| hears(m, &w.0)) {
                play.tweak_modulator(owner, &m.address(3).under(way), *v);
            }
        }
    }
    /// Every modulator that listens to a keyboard.
    fn sway_wheels(&self) -> impl Iterator<Item = (Owner, Path, &Modulator)> {
        let s = &self.now.session;
        let tracks = (0..s.tracks.len()).map(Owner::Track);
        let buses = s.routing.buses.iter().map(|b| Owner::Bus(b.id));
        let all = tracks.chain(buses).chain([Owner::PROJECT]);
        let all = all.flat_map(move |o| ways(s, o).into_iter().map(move |way| (o, way)));
        all.flat_map(move |(o, way)| {
            let list = model::all_in(s, o, way).into_iter().flat_map(|a| &a.list);
            list.filter(|m| m.kind == Kind::Midi)
                .map(move |m| (o, way, m))
        })
    }
    /// A controller, pitch bend or pressure has moved. What plays follows at
    /// once, and a pass that writes curves takes it down.
    pub(super) fn sway_midi(&mut self, message: LiveMidi, port: &str, ago: std::time::Duration) {
        let ((source, number, channel), v) = match message {
            LiveMidi::Control {
                channel,
                control,
                value,
            } => ((0, control, channel), value.min(127) as f32 / 127.),
            LiveMidi::Bend { channel, value } => {
                let v = value as f32 / if value < 0 { 8192. } else { 8191. };
                ((1, 0, channel), (v.clamp(-1., 1.) + 1.) / 2.)
            }
            LiveMidi::Pressure {
                channel,
                key: None,
                value,
            } => ((2, 0, channel), value.min(127) as f32 / 127.),
            _ => return,
        };
        let from = Wheel {
            port: port.into(),
            source,
            number,
            channel,
        };
        let moved: Vec<_> = self
            .sway_wheels()
            .filter(|(.., m)| hears(m, &from))
            .map(|(o, way, m)| (o, m.address(3).under(way)))
            .collect();
        if moved.is_empty() {
            return;
        }
        self.sway.wheels.retain(|w| w.0 != from);
        self.sway.wheels.push((from, v));
        for (owner, param) in moved {
            if self.strand_writes(owner) {
                self.controller(owner, param, v, ago);
            } else if let Some(play) = self.handplay.sounding(&self.play) {
                play.tweak_modulator(owner, &param, v);
            }
        }
    }

    // --------------------------------------------------------------- editing

    /// `hand` if a curve can take what is done.
    fn sway_ready(&self, hand: bool) -> Result<()> {
        if let Some(why) = self.sway_locked(hand) {
            anyhow::bail!(why);
        }
        Ok(())
    }
    fn sway_locked(&self, hand: bool) -> Option<&'static str> {
        if self.now.session.tracks.is_empty() {
            return Some(NO_TRACKS);
        }
        if self.capturing() {
            return Some(TAKING);
        }
        (self.live.running && !(hand && self.armed())).then_some(LIVE)
    }
    fn sway_change(&mut self, edit: impl FnOnce(&mut Session, Owner) -> Result<()>) -> Result<()> {
        self.sway_ready(false)?;
        let owner = self.sway_owner().context(NO_TRACKS)?;
        let base = self.now.clone();
        if let Err(e) = edit(&mut self.now.session, owner) {
            self.now = base;
            return Err(e);
        }
        self.commit(base);
        self.rebuild()
    }
    fn sway_edit(&mut self, edit: impl FnOnce(&mut Modulators) -> Result<()>) -> Result<()> {
        let way = self.sway_way();
        self.sway_change(|s, owner| {
            edit(model::all_mut_in(s, owner, way).context("Choose a track")?)
        })
    }
    /// Give a modulator a table, or take its table away.
    pub(super) fn sway_waves(&mut self, id: u16, own: Option<Own>) -> Result<()> {
        self.sway_edit(|all| {
            all.get_mut(id).context(NONE)?.waves = own;
            Ok(())
        })
    }
    pub(super) fn sway_add(&mut self, kind: Kind) -> Result<()> {
        let homes = self.sway_homes();
        let at = self.sway_home(&homes);
        let before = self.sway_id().unwrap_or(0);
        let mine = self.fresh_modulator(kind);
        let way = self.sway_way();
        let mut id = 0;
        self.sway_change(|s, owner| {
            let home = homes.get(at).context("Choose a device")?.0;
            model::settle_in(s, owner, way, home);
            // Its identity may have been given just now.
            let homes = model::homes_in(s, owner, way);
            let home = homes.get(at).context("Choose a device")?.0;
            let all = model::all_mut_in(s, owner, way).context("Choose a track")?;
            let mut new = Modulator::new(kind, home);
            if let Some(m) = mine {
                (new.params, new.port) = (m.params, m.port);
            }
            id = all.add(new)?;
            if kind.feeds().first().is_some_and(|name| *name != "Trigger") {
                // It takes in the one that was chosen, to begin with.
                let from = all.get(before).map(|m| Input {
                    modulator: m.id,
                    output: 0,
                });
                all.wire(id, 0, from)?;
            }
            if kind == Kind::Voicing {
                later::steer(s, owner, way, id)?;
            }
            Ok(())
        })?;
        self.sway.id = id;
        (self.sway.route, self.sway.step) = (0, 0);
        self.status = format!(
            "{} added   •   {} assigns it, {} changes its kind",
            self.sway_title(id),
            self.key_text("modulator.assign"),
            self.key_text("modulator.kind-next"),
        );
        Ok(())
    }
    fn sway_remove(&mut self) -> Result<()> {
        let id = self.sway_id().context(NONE)?;
        let (row, title) = (self.sway_row(), self.sway_title(id));
        self.sway_edit(|all| all.remove(id).map(drop).context(NONE))?;
        let at = row.iter().position(|x| *x == id).unwrap_or(0);
        let next = row.get(at + 1).or(at.checked_sub(1).map(|i| &row[i]));
        self.sway.id = next.copied().unwrap_or(0);
        self.status = format!("{title} removed   •   Ctrl+Z to undo");
        Ok(())
    }
    /// How far the chosen modulator moves a parameter.
    fn sway_amount(&self, owner: Owner, param: &Param) -> Option<f32> {
        let (id, output) = (self.sway_id()?, self.sway_output());
        let all = model::all_in(&self.now.session, owner, self.sway_way())?;
        let mut found = all.reaching(param);
        found
            .find(|(m, r)| m.id == id && r.output == output)
            .map(|(_, r)| r.amount)
    }
    /// Put a route in the session, and in what is playing if it knows it.
    fn sway_put(&mut self, id: u16, output: u8, param: &Param, amount: f32) -> Result<()> {
        let owner = self.sway_owner().context(NO_TRACKS)?;
        let way = self.sway_way();
        let amount = (amount * 1000.).round() / 1000.;
        let s = &mut self.now.session;
        let known = |s: &Session| {
            let all = model::all_in(s, owner, way);
            all.is_some_and(|all| {
                let mut found = all.reaching(param);
                found.any(|(m, r)| m.id == id && r.output == output)
            })
        };
        let new = !known(s);
        let route = model::assign_in(s, owner, way, id, output, param, amount)?;
        self.sway.route = route;
        if new {
            return self.rebuild();
        }
        let to = Param::Route {
            modulator: id,
            route,
        };
        let to = to.under(way);
        if let Some(play) = self.handplay.sounding(&self.play) {
            play.tweak_modulator(owner, &to, (amount.clamp(-1., 1.) + 1.) / 2.);
        }
        Ok(())
    }
    fn sway_says(&mut self, param: &Param) {
        let Some(owner) = self.sway_owner() else {
            return;
        };
        let whole = param.clone().under(self.sway_way());
        let name = auto::info(&self.now.session, owner, &whole).map(|i| i.label());
        let amount = self.sway_amount(owner, param);
        let own = if self
            .sway_owner()
            .is_some_and(|o| model::per_note(&self.now.session, o, param))
            && self.sway_chosen().is_some_and(Modulator::noted)
        {
            "   •   Each note by itself"
        } else {
            ""
        };
        self.status = format!(
            "{}   {} by {}{own}",
            name.unwrap_or_default(),
            amount.map_or("not moved".into(), percent),
            self.sway_title(self.sway_id().unwrap_or(0)),
        );
    }
    /// Change how far the chosen modulator moves a parameter by some steps.
    fn sway_turn(&mut self, owner: Owner, param: &Param, by: f32) -> Result<()> {
        self.sway_ready(false)?;
        if let Some(why) = self.sway_refused(owner, param) {
            anyhow::bail!(why);
        }
        let id = self.sway_id().context(NONE)?;
        let now = self.sway_amount(owner, param).unwrap_or(0.);
        let next = (now + by).clamp(-1., 1.);
        let next = (next * 1000.).round() / 1000.;
        let (output, way) = (self.sway_output(), self.sway_way());
        self.sway_change(|s, owner| {
            model::assign_in(s, owner, way, id, output, param, next).map(drop)
        })?;
        self.sway_says(param);
        Ok(())
    }
    fn sway_unassign(&mut self, owner: Owner, param: &Param) -> Result<()> {
        let id = self.sway_id().context(NONE)?;
        let output = self.sway_output();
        let all = model::all_in(&self.now.session, owner, self.sway_way()).context(NONE)?;
        let route = all
            .reaching(param)
            .find(|(m, r)| m.id == id && r.output == output)
            .map(|(_, r)| r.id)
            .context("This knob is not moved by it")?;
        self.sway_edit(|all| {
            all.disconnect(id, route);
            Ok(())
        })?;
        self.sway_says(param);
        Ok(())
    }
    /// Give a setting of the chosen modulator a value, or write it to a curve.
    fn sway_set(&mut self, param: usize, v: f32, how: Hold) {
        let (Some(owner), Some(m)) = (self.sway_owner(), self.sway_chosen()) else {
            return;
        };
        let spec = &m.kind.specs()[param];
        let v = spec.land(spec.norm(v));
        let way = self.sway_way();
        let (address, norm, id) = (m.address(param).under(way), spec.norm(v), m.id);
        if self.armed() {
            self.take_hold(owner, address, norm, how);
            return;
        }
        let all = model::all_mut_in(&mut self.now.session, owner, way);
        if let Some(m) = all.and_then(|all| all.get_mut(id)) {
            m.params[param] = v;
        }
        if let Some(play) = self.handplay.sounding(&self.play) {
            play.tweak_modulator(owner, &address, norm);
        }
    }

    // ------------------------------------------------------------- the page

    /// Leave for the page of modulators, or come back to where it was opened.
    pub fn open_modulators(&mut self) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), NO_TRACKS);
        let homes = self.sway_homes();
        let at = self.sway_home(&homes);
        let owner = self.sway_owner();
        let id = self.sway_id();
        self.sway.bus = match owner {
            Some(Owner::Bus(id)) => Some(id),
            _ => None,
        };
        self.action(Action::Tab(Tab::Tools(PAGE)))?;
        self.sway.home = Some(at);
        self.sway.id = id.unwrap_or(self.sway.id);
        self.sway.place = Some((self.tab, owner, self.sway_way(), 0));
        self.status = "Left click raises, right click lowers, Ctrl makes fine steps".into();
        Ok(())
    }
    /// The page of one modulator, wherever it is.
    pub(super) fn show_modulator(&mut self, owner: Owner, way: Path, id: u16) -> Result<()> {
        let all = model::all_in(&self.now.session, owner, way);
        let home = all.and_then(|all| all.get(id)).map(|m| m.home);
        let home = home.context("This modulator is gone")?;
        let homes = model::homes_in(&self.now.session, owner, way);
        self.walk_to(way);
        self.sway.bus = match owner.host() {
            Owner::Bus(id) => Some(id),
            _ => None,
        };
        self.action(Action::Tab(Tab::Tools(PAGE)))?;
        self.sway.home = Some(homes.iter().position(|h| h.0 == home).unwrap_or(0));
        self.sway.id = id;
        self.sway.place = Some((self.tab, Some(owner), way, 0));
        Ok(())
    }
    /// What the setting in a row of the page is, by its place in the kind.
    fn sway_setting(&self, i: usize) -> Option<usize> {
        let t = self.panel.tools.get(i)?;
        if t.group != SET && t.group != MORE {
            return None;
        }
        let m = self.sway_chosen()?;
        let all = shown(m, self.sway_step());
        let n = all.len();
        let mut all = all.into_iter().enumerate();
        let here =
            |(i, x): &(usize, (&str, Option<usize>))| x.0 == t.label && card(*i, n) == t.group;
        all.find(here)?.1 .1
    }
    /// The parameter behind a control of the page.
    pub(super) fn sway_param(&self, i: usize) -> Option<(Owner, Param)> {
        let owner = self.sway_owner()?;
        let m = self.sway_chosen()?;
        let t = self.panel.tools.get(i)?;
        if m.kind == Kind::Global && t.group == SET && t.label == "Position" {
            return Some((Owner::PROJECT, Param::Global(m.param(0) as u8)));
        }
        if t.group == ROUTE && matches!(t.label.as_str(), "Amount" | "Fine amount") {
            let to = Param::Route {
                modulator: m.id,
                route: self.sway_route()?,
            };
            return Some((owner, to.under(self.sway_way())));
        }
        let to = m.address(self.sway_setting(i)?);
        Some((owner, to.under(self.sway_way())))
    }
    /// The parameter behind a part of the page or of the row.
    pub(super) fn sway_part(&self, part: Part) -> Option<(Owner, Param)> {
        if let Part::Card(at, param) = part {
            return self.sway_card(at, param);
        }
        let (owner, m) = (self.sway_owner()?, self.sway_chosen()?);
        let to = match part {
            Part::Amount(route) | Part::Line(route) => Param::Route {
                modulator: m.id,
                route,
            },
            Part::Picture if m.kind == Kind::Global => {
                return Some((Owner::PROJECT, Param::Global(m.param(0) as u8)));
            }
            Part::Picture => m.address(m.kind.played()?),
            _ => return None,
        };
        Some((owner, to.under(self.sway_way())))
    }
    /// Everything a modulator can be assigned to, in signal order.
    fn sway_targets(&self) -> Vec<Param> {
        let Some(owner) = self.sway_owner() else {
            return vec![];
        };
        let s = &self.now.session;
        let mut out = auto::list(s, owner);
        let voice = auto::Place::ALL.map(Param::Voice);
        let way = self.sway_way();
        out.extend(voice.into_iter().map(|p| p.under(way)));
        out.retain(|p| auto::info(s, owner, p).is_some());
        let mut out: Vec<Param> = out.iter().filter_map(|p| Some(p.past(way)?.into_owned())).collect();
        out.retain(|p| self.sway_refused(owner, p).is_none());
        // Those of the modulator's own device come first.
        if let Some(home) = self.sway_chosen().map(|m| m.home) {
            out.sort_by_key(|p| !beside(home, p));
        }
        out
    }
    /// What these are called in a list, by the devices that they belong to.
    fn sway_goal_row<'a>(&'a self, all: &'a [Param]) -> impl Fn(usize) -> choices::Row + 'a {
        let (owner, way) = (self.sway_owner(), self.sway_way());
        move |i| {
            let whole = all[i].clone().under(way);
            let info = owner.and_then(|o| auto::info(&self.now.session, o, &whole));
            let row = match info {
                Some(i) => choices::Row::new(i.name).within(i.group),
                None => choices::Row::new("No setting"),
            };
            row.id(i as u64)
        }
    }
    pub(super) fn sway_tools(&self) -> Vec<Tool> {
        let Some(owner) = self.sway_owner() else {
            return vec![];
        };
        let m = self.sway_chosen();
        let row = self.sway_row();
        let none = || "None".to_string();
        let at = m.and_then(|m| row.iter().position(|id| *id == m.id));
        let mut out = vec![
            tool(ONE, "Of", self.sway_name(), false),
            tool(
                ONE,
                "Modulator",
                m.map_or_else(none, |m| self.sway_title(m.id)),
                false,
            ),
            tool(ONE, "Kind", m.map_or("None", |m| m.kind.name()), false),
            tool(ONE, "Add or remove", row.len(), false),
            tool(
                ONE,
                "Move",
                at.map_or_else(none, |i| format!("{} of {}", i + 1, row.len())),
                false,
            ),
            tool(
                ONE,
                "Power",
                if m.is_some_and(|m| m.on) { "On" } else { "Off" },
                m.is_some_and(|m| m.on),
            ),
            tool(
                ONE,
                "Assign",
                if self.sway.assign {
                    "Choose a knob".into()
                } else {
                    self.key_text("modulator.assign")
                },
                self.sway.assign,
            ),
        ];
        let Some(m) = m else { return out };
        let s = &self.now.session;
        let all = shown(m, self.sway_step());
        let n = all.len();
        for (i, (label, param)) in all.into_iter().enumerate() {
            let specs = m.kind.specs();
            let input = |i: usize| match m.input(i) {
                Some(x) => {
                    let kind = self.sway_all().and_then(|all| all.get(x.modulator));
                    let outputs = kind.map_or(&["Output"][..], |m| m.kind.outputs());
                    let title = self.sway_title(x.modulator);
                    match outputs.len() {
                        1 => title,
                        _ => format!("{title} {}", outputs[x.output as usize % outputs.len()]),
                    }
                }
                None => none(),
            };
            let value = match (param, label) {
                (Some(i), "Knob") if m.kind == Kind::Global => {
                    // With the name it was given, if it was.
                    let (knob, plain) = (m.param(i) as usize, specs[i].show(m.param(i)));
                    match s.globals.name(knob) {
                        name if name == format!("Knob {plain}") => plain,
                        name => format!("{plain}, {name}"),
                    }
                }
                (Some(_), "Module") if m.kind == Kind::Offered => self.sway_offered(m),
                (Some(i), "Place") if m.kind == Kind::Key => later::key_at(m.param(i)),
                (_, "Begin with") => later::layout(m),
                (_, "All numbers") => "Type".into(),
                (Some(i), _) => match later::joined(m, i) {
                    Some(both) => both.into(),
                    None if m.kind == Kind::VoltIn && i == 0 => self.gauge_text(m.param(i)),
                    None => specs[i].show(m.param(i)),
                },
                (_, "Position") => {
                    let knob = Param::Global(m.param(0) as u8);
                    let v = self.param_now(Owner::PROJECT, &knob).unwrap_or(0.);
                    format!("{:.1}%", v * 100.)
                }
                (_, "Source") => match self.sway_owner() {
                    Some(owner) => {
                        self.heard_name(Listening::Modulator(owner, self.sway_way(), m.id))
                    }
                    None => none(),
                },
                (_, "Add point or remove") => m.used().to_string(),
                (_, "Own table") => match &m.waves {
                    None => "None".into(),
                    own => waves::named(own.as_ref()),
                },
                (_, "Load table") => "Browse".into(),
                (_, label) if m.rows().is_some_and(|r| r.one == label) => {
                    self.sway_row_name(m)
                }
                (_, "Port") => match m.port.as_str() {
                    "" => "Any".into(),
                    port => self.port_name(port),
                },
                (_, label) if later::feed(m.kind, label).is_some() => {
                    input(later::feed(m.kind, label).unwrap_or(0))
                }
                _ => {
                    let track = s.tracks.iter();
                    let heard = |t: &&session::Track| m.key != 0 && t.lane.routing.id == m.key;
                    let found = track.clone().find(heard);
                    found.map_or_else(none, |t| t.lane.name.clone())
                }
            };
            let moved =
                param.is_some_and(|i| model::moves_in(s, owner, self.sway_way(), &m.address(i)));
            out.push(tool(card(i, n), label, value, moved));
        }
        let lines = self.sway_lines();
        let r = lines.iter().position(|l| l.chosen);
        let line = r.map(|i| &lines[i]);
        let amount = line.map_or_else(none, |l| percent(l.amount));
        out.extend([
            tool(
                ROUTE,
                "Route",
                r.map_or_else(none, |i| format!("{} of {}", i + 1, lines.len())),
                false,
            ),
            tool(
                ROUTE,
                "Goes to",
                line.map_or_else(none, |l| l.name.clone()),
                false,
            ),
            tool(ROUTE, "Amount", &amount, false),
            tool(ROUTE, "Fine amount", &amount, false),
            tool(
                ROUTE,
                "Active",
                line.map_or("None", |l| if l.on { "On" } else { "Off" }),
                line.is_some_and(|l| l.on),
            ),
            tool(ROUTE, "Add route or remove", lines.len(), false),
        ]);
        if m.kind.outputs().len() > 1 {
            let name = line.and_then(|l| l.output);
            out.push(tool(ROUTE, "Uses", name.unwrap_or("None"), false));
        }
        if let Some(on) = line.and_then(|l| l.around) {
            let how = if on { "Comes round" } else { "Stops" };
            out.push(tool(ROUTE, "Past the end", how, on));
        }
        if let Some(on) = line.and_then(|l| l.down) {
            let how = if on { "Only down" } else { "Up and down" };
            out.push(tool(ROUTE, "Level goes", how, on));
        }
        if let Some(on) = line.and_then(|l| l.gently) {
            let how = if on { "Gently" } else { "At once" };
            out.push(tool(ROUTE, "Moves", how, on));
        }
        if m.kind == Kind::Signal {
            let how = match line.and_then(|l| l.quick) {
                Some(true) => "On every frame",
                Some(false) => "Every 16 frames",
                None => "None",
            };
            out.push(tool(ROUTE, "Acts", how, false));
        }
        if m.kind == Kind::Sets {
            let amount = self.sway_cell().map(|c| percent(c.1));
            let amount = amount.unwrap_or_else(none);
            out.push(tool(ROUTE, "Amount at step", amount, false));
        }
        out
    }
    /// Why the page has no such control, for those that come and go.
    pub(super) fn sway_missing(&self, group: &str, label: &str) -> Option<&'static str> {
        if self.now.session.tracks.is_empty() {
            return Some(NO_TRACKS);
        }
        if group == ONE {
            return None;
        }
        let Some(m) = self.sway_chosen() else {
            return Some(NONE);
        };
        if group == ROUTE {
            return match label {
                "Uses" => (m.kind.outputs().len() < 2).then_some(SINGLE),
                "Past the end" => self.sway_around_refusal(),
                "Level goes" => self.sway_down_refusal(),
                "Moves" => self.sway_gently_refusal(),
                "Acts" => {
                    (m.kind != Kind::Signal).then_some("Only a sound wave can act on every frame")
                }
                "Amount at step" => {
                    (m.kind != Kind::Sets).then_some("Only step amounts have one for each step")
                }
                _ => None,
            };
        }
        let all = shown(m, 0);
        let n = all.len();
        let has = all
            .iter()
            .enumerate()
            .any(|(i, x)| x.0 == label && card(i, n) == group);
        (!has).then_some("This kind of modulator has no such setting")
    }
    pub(super) fn sway_tool(&mut self, i: usize, d: i32) -> Result<()> {
        let t = self.panel.tools.get(i).context("Control changed")?;
        let (group, label) = (t.group, t.label.clone());
        let fine = self.midi.roll.mods.ctrl;
        if group == ONE {
            return match label.as_str() {
                "Of" => self.sway_key(Key::Home(d)),
                "Modulator" => self.sway_key(Key::Next(d)),
                "Kind" => self.sway_key(Key::Kind(d)),
                "Add or remove" if d > 0 => self.sway_key(Key::Add),
                "Add or remove" => self.sway_key(Key::Remove),
                "Move" => self.sway_key(Key::Move(d)),
                "Power" => self.sway_key(Key::Power),
                _ => self.sway_key(Key::Assign),
            };
        }
        let m = &self.sway_chosen().context(NONE)?.clone();
        let (id, kind) = (m.id, m.kind);
        if group == ROUTE {
            return self.sway_route_tool(&label, d, fine);
        }
        if let Some(param) = self.sway_setting(i) {
            let spec = &kind.specs()[param];
            // Steps are taken from what is shown, which a curve may have moved.
            let v = match kind {
                Kind::Offered if param == 0 => self.sway_offer(m, d)?,
                // Points of the curve over the keys go from key to key.
                Kind::Key if spec.name.ends_with("Place") => {
                    model::keyed::snapped(m.param(param) + d as f32 / model::keyed::LAST)
                }
                Kind::VoltIn if param == 0 => self.gauge_step(m.param(0), d)?,
                _ if later::joined(m, param).is_some() => 0.,
                _ => choices::settings::setting(spec, m.param(param), d, fine)?,
            };
            let both = later::joined(m, param).is_some();
            let both = both.then(|| later::join_turn(m, d)).transpose()?;
            let v = if spec.steps() > 0 { v.round() } else { v };
            let hand = self.armed();
            self.sway_ready(hand)?;
            let base = self.now.clone();
            let (owner, way) = (self.sway_owner().context(NO_TRACKS)?, self.sway_way());
            let all = model::all_mut_in(&mut self.now.session, owner, way).context(NONE)?;
            let m = all.get_mut(id).context(NONE)?;
            match both {
                Some(next) => later::join(m, next),
                None => m.params[param] = v,
            }
            self.commit(base);
            self.rebuild()?;
            self.wires_noted();
            return Ok(());
        }
        match label.as_str() {
            "Add point or remove" => match self.sway_point_refusal(d > 0) {
                Some(why) => {
                    self.status = why.into();
                    Ok(())
                }
                None => self.sway_key(Key::Point(d > 0)),
            },
            "All numbers" => self.sway_numbers_ask(),
            "Begin with" => self.sway_layout(None, d),
            "Position" => {
                let step = if fine { 0.005 } else { 0.05 };
                let knob = m.param(0) as usize;
                self.sway_ready(self.armed())?;
                let base = self.now.clone();
                let now = self.now.session.globals.value(knob);
                let v = (now + step * d as f32).clamp(0., 1.);
                let v = (v * 1000.).round() / 1000.;
                auto::write(
                    &mut self.now.session,
                    Owner::PROJECT,
                    &Param::Global(knob as u8),
                    v,
                )?;
                self.commit(base);
                self.rebuild()
            }
            one if m.rows().is_some_and(|r| r.one == one) => {
                let name = |i: usize| (i + 1).to_string();
                self.sway.step = choices::pick(self.sway_step(), d, m.used().max(1), name)?;
                Ok(())
            }
            "Own table" => {
                let now = m.waves.clone();
                let owner = self.sway_owner().context(NO_TRACKS)?;
                self.waves_step(Goal::Modulator(owner, self.sway_way(), id), now.as_ref(), d)
            }
            "Load table" => {
                let owner = self.sway_owner().context(NO_TRACKS)?;
                self.waves_browse(Goal::Modulator(owner, self.sway_way(), id))
            }
            "Port" => {
                let mut all = vec![String::new()];
                all.extend(self.control.ports.all().into_iter().map(|p| p.0));
                // One that is not plugged in keeps its place.
                if !all.contains(&m.port) {
                    all.push(m.port.clone());
                }
                let name = |p: &String| match p.as_str() {
                    "" => "Any port".into(),
                    id => self.port_name(id),
                };
                let next = choices::turn(&all, &m.port, d, name)?;
                self.sway_edit(|all| {
                    all.get_mut(id).context(NONE)?.port = next;
                    Ok(())
                })
            }
            "Source" => {
                let owner = self.sway_owner().context(NONE)?;
                let who = Listening::Modulator(owner, self.sway_way(), id);
                self.source_tool(who, d)
            }
            "Track" => {
                let tracks = &self.now.session.tracks;
                let now = tracks
                    .iter()
                    .position(|t| m.key != 0 && t.lane.routing.id == m.key);
                let name = |i: usize| match i.checked_sub(1) {
                    None => choices::Row::new("None"),
                    Some(i) => choices::Row::new(&tracks[i].lane.name).within("Tracks").id(i as u64),
                };
                let next = choices::pick(now.map_or(0, |i| i + 1), d, tracks.len() + 1, name)?;
                let way = self.sway_way();
                self.sway_change(|s, owner| {
                    let key = match next.checked_sub(1) {
                        Some(i) => match routing::track_key(s, i)? {
                            Side::Track(id) => id,
                            _ => 0,
                        },
                        None => 0,
                    };
                    let all = model::all_mut_in(s, owner, way).context(NONE)?;
                    all.get_mut(id).context(NONE)?.key = key;
                    Ok(())
                })
            }
            _ => {
                let input = later::feed(kind, &label).context("Control changed")?;
                let all = self.sway_all().context(NONE)?;
                // Only those that do not depend on this one.
                let mut choices = vec![None];
                for m in all.list.iter().filter(|m| m.id != id) {
                    for output in 0..m.kind.outputs().len() as u8 {
                        let from = Some(Input {
                            modulator: m.id,
                            output,
                        });
                        let mut trial = all.clone();
                        if trial.wire(id, input, from).is_ok() {
                            choices.push(from);
                        }
                    }
                }
                let now = all.get(id).and_then(|m| m.input(input));
                let at = choices.iter().position(|c| *c == now).unwrap_or(0);
                if choices.len() == 1 {
                    self.status = "Add another modulator first, which this can take in".into();
                    return Ok(());
                }
                let name = |i: usize| match choices[i] {
                    None => "None".into(),
                    Some(from) => {
                        let names = all.get(from.modulator).map_or(&[][..], |m| m.kind.outputs());
                        let title = all.title(from.modulator);
                        match names.get(from.output as usize) {
                            Some(name) if names.len() > 1 => format!("{title}, {name}"),
                            _ => title,
                        }
                    }
                };
                let next = choices[choices::pick(at, d, choices.len(), name)?];
                self.sway_edit(|all| all.wire(id, input, next))
            }
        }
    }
    fn sway_route_tool(&mut self, label: &str, d: i32, fine: bool) -> Result<()> {
        let m = self.sway_chosen().context(NONE)?;
        let id = m.id;
        let route = self.sway_route();
        let at = m.routes.iter().position(|r| Some(r.id) == route);
        let owner = self.sway_owner().context(NO_TRACKS)?;
        let way = self.sway_way();
        if label == "Add route or remove" && d > 0 {
            // The first parameter it does not move yet. Another is chosen next.
            let used: Vec<_> = m.routes.iter().map(|r| r.to.clone()).collect();
            let mut free = self.sway_targets();
            free.retain(|p| !used.contains(p));
            ensure!(!free.is_empty(), "It moves everything there is already");
            let row = self.sway_goal_row(&free);
            let to = free[choices::choose(None, free.len(), row, || Ok(0))?].clone();
            let output = self.sway_output();
            let mut new = 0;
            self.sway_change(|s, owner| {
                new = model::assign_in(s, owner, way, id, output, &to, 0.25)?;
                Ok(())
            })?;
            self.sway.route = new;
            return Ok(());
        }
        let Some(at) = at else {
            self.status = "Assign it to a knob first, or add a route here".into();
            return Ok(());
        };
        let now = m.routes[at].clone();
        match label {
            "Route" => {
                let name = |i: usize| {
                    let label = &m.routes[i].label;
                    choices::Row::new(if label.is_empty() { "No setting" } else { label.as_str() })
                        .id(m.routes[i].id)
                };
                let next = choices::pick(at, d, m.routes.len(), name)?;
                self.sway.route = m.routes[next].id;
                Ok(())
            }
            "Goes to" => {
                let used = |p: &Param| {
                    let mut all = m.routes.iter();
                    *p != now.to && all.any(|r| r.to == *p && r.output == now.output)
                };
                let all: Vec<_> = self.sway_targets();
                let all: Vec<_> = all.into_iter().filter(|p| !used(p)).collect();
                let here = all.iter().position(|p| *p == now.to);
                let first = match here {
                    Some(i) => cycle(i, d, all.len()),
                    None => 0,
                };
                let list = self.sway_all().filter(|_| choices::listing()).cloned();
                let trial = std::cell::RefCell::new(list.unwrap_or_default());
                let first = {
                let name = self.sway_goal_row(&all);
                let row = |i: usize| {
                    let mut list = trial.borrow_mut();
                    let r = list.get_mut(id).map(|m| &mut m.routes[at]);
                    let old = r.map(|r| std::mem::replace(&mut r.to, all[i].clone()));
                    let fits = list.valid();
                    if let (Some(m), Some(old)) = (list.get_mut(id), old) {
                        m.routes[at].to = old;
                    }
                    name(i).refused((!fits).then_some("This would move itself in the end"))
                };
                choices::choose(here, all.len(), row, || Ok(first))?
                };
                self.sway_change(|s, owner| {
                    // On past those that would make a loop.
                    for k in 0..all.len() as i32 {
                        let to = &all[cycle(first, k * d, all.len())];
                        let whole = to.clone().under(way);
                        let label = auto::info(s, owner, &whole).map(|i| i.label());
                        let list = model::all_mut_in(s, owner, way).context(NONE)?;
                        let old = list.clone();
                        let m = list.get_mut(id).context(NONE)?;
                        let (kind, r) = (m.kind, &mut m.routes[at]);
                        r.to = to.clone();
                        r.label = label.unwrap_or_default().chars().take(200).collect();
                        r.around &= model::round::meets(to);
                        r.down &= model::fine::meets(kind, to);
                        r.eased &= model::eased::meets(to);
                        if list.valid() {
                            auto::settle(s, owner, &whole);
                            return Ok(());
                        }
                        *list = old;
                    }
                    anyhow::bail!("There is nothing else to move")
                })
            }
            "Amount" | "Fine amount" => {
                let by = if fine || label == "Fine amount" {
                    FINE
                } else {
                    STEP
                };
                let amount = (now.amount + by * d as f32).clamp(-1., 1.);
                let hand = self.armed();
                self.sway_ready(hand)?;
                let base = self.now.clone();
                let all = model::all_mut_in(&mut self.now.session, owner, way).context(NONE)?;
                all.get_mut(id).context(NONE)?.routes[at].amount = (amount * 1000.).round() / 1000.;
                self.commit(base);
                self.rebuild()
            }
            "Active" => self.sway_switch(now.id),
            "Past the end" => self.sway_around(),
            "Level goes" => self.sway_down(),
            "Moves" => self.sway_gently(),
            "Acts" => {
                self.status = "The setting itself decides how often it is looked at".into();
                Ok(())
            }
            "Amount at step" => {
                let by = if fine { FINE } else { STEP };
                self.sway_turn(owner, &now.to, by * d as f32)
            }
            "Uses" => self.sway_edit(|all| {
                let m = all.get_mut(id).context(NONE)?;
                let names = m.kind.outputs();
                let r = &mut m.routes[at];
                r.output = choices::pick(r.output.into(), d, names.len(), |i| names[i])? as u8;
                Ok(())
            }),
            _ => self.sway_drop(now.id),
        }
    }
    fn sway_switch(&mut self, route: u16) -> Result<()> {
        let id = self.sway_id().context(NONE)?;
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            let r = m.routes.iter_mut().find(|r| r.id == route);
            let r = r.context("This route is gone")?;
            r.on = !r.on;
            Ok(())
        })
    }
    fn sway_drop(&mut self, route: u16) -> Result<()> {
        let id = self.sway_id().context(NONE)?;
        self.sway_edit(|all| {
            all.disconnect(id, route);
            Ok(())
        })?;
        self.status = "Route removed   •   Ctrl+Z to undo".into();
        Ok(())
    }

    // ------------------------------------------------------------- keyboard

    /// Settings on this page that the keys can go through, each with its place
    /// in the list of controls if the page has one.
    fn sway_spots(&self) -> Vec<(Option<usize>, Param)> {
        let Some(owner) = self.sway_owner() else {
            return vec![];
        };
        let of = |a: Action| {
            self.sway_control(a)
                .filter(|(o, _)| *o == owner)
                .map(|x| x.1)
        };
        let mut out: Vec<(Option<usize>, Param)> = vec![];
        if !self.panel.tools.is_empty() {
            let all = 0..self.panel.tools.len();
            out.extend(all.filter_map(|i| Some((Some(i), of(Tool(i))?))));
        } else if let Some(p) = self.patch_shown() {
            let nodes = p.nodes.iter();
            let all = nodes.flat_map(|n| (0..n.params.len()).map(|k| (n.id, k)));
            out.extend(all.filter_map(|(n, k)| {
                let (o, p) = self.patch_address(n, k as u8)?;
                Some((None, self.sway_inner(o, &p)?))
            }));
        } else {
            // What the panel shows lies between its tabs and the row.
            let row = |h: &Hit| matches!(h.action, Sway(p) if !matches!(p, Part::Card(..)));
            let tabs = self.hits.iter().position(|h| matches!(h.action, Tab(_)));
            let end = self.hits.iter().position(row).unwrap_or(self.hits.len());
            let on_show = &self.hits[tabs.unwrap_or(0).min(end)..end];
            for h in on_show {
                let new = of(h.action).filter(|p| out.iter().all(|x| x.1 != *p));
                out.extend(new.map(|p| (None, p)));
            }
        }
        out.retain(|(_, p)| self.sway_refused(owner, p).is_none());
        out
    }
    /// The setting that the keys work on.
    fn sway_spot(&self) -> Option<Param> {
        if self.panel.tools.is_empty() {
            return self.sway.spot.clone();
        }
        let (owner, param) = self.parameter(Tool(self.panel.focus?))?;
        self.sway_inner(owner, &param)
    }
    pub(super) fn sway_key(&mut self, k: Key) -> Result<()> {
        if let Some(why) = self.sway_refusal(k) {
            if matches!(k, Key::Next(_)) {
                // Looking for one where there is none is no mistake.
                self.status = why.into();
                return Ok(());
            }
            anyhow::bail!(why);
        }
        self.sway_release()?;
        self.sway.moved = false;
        let id = self.sway_id();
        match k {
            Key::Assign => {
                (self.arrange.focus, self.inspector.focus) = (false, false);
                self.sway.at = self.sway_way();
                self.sway.assign = !self.sway.assign;
                self.sway.id = id.unwrap_or(0);
                if self.sway.assign {
                    self.status = format!(
                        "Drag a knob to let {} move it   •   Tab and Enter do it by keys, Esc ends",
                        self.sway_title(self.sway.id)
                    );
                } else {
                    self.status.clear();
                }
            }
            Key::Leave => {
                self.sway.assign = false;
                self.sway.spot = None;
                self.status = "Done assigning".into();
            }
            Key::Target(d) => {
                let all = self.sway_spots();
                let now = self.sway_spot();
                let at = now.and_then(|p| all.iter().position(|x| x.1 == p));
                let next = match at {
                    Some(i) => cycle(i, d, all.len()),
                    None if d > 0 => 0,
                    None => all.len() - 1,
                };
                let (place, param) = all[next].clone();
                match place {
                    Some(i) => self.panel.focus = Some(i),
                    None => self.sway.spot = Some(param.clone()),
                }
                self.sway_says(&param);
            }
            Key::Amount(d, fine) => {
                let to = self.sway_spot().context("Choose a knob with Tab first")?;
                let owner = self.sway_owner().context(NO_TRACKS)?;
                let by = if fine { FINE } else { STEP };
                self.sway_turn(owner, &to, by * d as f32)?;
            }
            Key::Unassign => {
                let to = self.sway_spot().context("Choose a knob with Tab first")?;
                let owner = self.sway_owner().context(NO_TRACKS)?;
                self.sway_unassign(owner, &to)?;
            }
            Key::Next(d) => {
                let row = self.sway_row();
                let at = row.iter().position(|x| Some(*x) == id).unwrap_or(0);
                let name = |i: usize| choices::Row::new(self.sway_title(row[i])).id(row[i]);
                self.sway.id = row[choices::pick(at, d, row.len(), name)?];
                (self.sway.route, self.sway.step) = (0, 0);
                self.sway.trail.clear();
                self.status = format!("{} chosen", self.sway_title(self.sway.id));
            }
            Key::Home(d) => {
                let homes = self.sway_homes();
                let name = |i: usize| choices::Row::new(&homes[i].1).id(i as u64);
                let next = choices::pick(self.sway_home(&homes), d, homes.len(), name)?;
                self.sway.home = Some(next);
                self.sway.moved = false;
                self.sway.assign &= self.sway_id().is_some();
                self.status = format!("Modulators of {}", homes[next].1);
            }
            Key::Add => self.sway_add(Kind::Lfo)?,
            Key::Remove => self.sway_remove()?,
            Key::Move(d) => {
                let id = id.context(NONE)?;
                self.sway_edit(|all| {
                    all.shift(id, d);
                    Ok(())
                })?;
            }
            Key::Kind(d) => {
                let m = self.sway_chosen().context(NONE)?;
                let (id, old) = (m.id, m.kind);
                let next = choices::turn(&Kind::ALL, &old, d, |k| k.name())?;
                let way = self.sway_way();
                self.sway_change(|s, owner| later::retype(s, owner, way, id, next))?;
                self.sway.id = id;
                self.status = format!("{}: {}", next.name(), next.about());
            }
            Key::Power => {
                let id = id.context(NONE)?;
                self.sway_edit(|all| {
                    let m = all.get_mut(id).context(NONE)?;
                    m.on = !m.on;
                    Ok(())
                })?;
            }
            Key::Output => {
                let m = self.sway_chosen().context(NONE)?;
                let (names, steps) = (m.kind.outputs(), m.used());
                let sets = m.kind == Kind::Sets;
                let n = if sets { steps } else { names.len() };
                let next = match sets {
                    true => choices::pick(self.sway_output().into(), 1, n, |i| (i + 1).to_string()),
                    false => choices::pick(self.sway_output().into(), 1, n, |i| names[i]),
                }?;
                if sets {
                    self.sway.step = next;
                } else {
                    self.sway.output = next as u8;
                }
                self.status = format!("Assigning {}", names[next]);
            }
            Key::Point(true) => self.sway_point_add()?,
            Key::Point(false) => self.sway_point_remove()?,
        }
        Ok(())
    }
    /// Why a key cannot do its work now.
    pub(super) fn sway_refusal(&self, k: Key) -> Option<&'static str> {
        if !self.sway_strip() {
            return Some("Open a page with modulators first");
        }
        let none = || self.sway_id().is_none().then_some(NONE);
        let spot = || Some((self.sway_owner()?, self.sway_spot()?));
        let knob = || spot().is_none().then_some("Choose a knob with Tab first");
        match k {
            Key::Home(_) => None,
            Key::Assign | Key::Next(_) => none(),
            Key::Leave => (!self.sway.assign).then_some("Nothing is being assigned"),
            Key::Target(_) => none().or_else(|| {
                let empty = self.sway_spots().is_empty();
                empty.then_some("Nothing on this page can be modulated")
            }),
            Key::Output => none().or_else(|| {
                let two = self
                    .sway_chosen()
                    .is_some_and(|m| m.kind.outputs().len() > 1);
                (!two).then_some(SINGLE)
            }),
            Key::Point(more) => none()
                .or_else(|| self.sway_point_refusal(more))
                .or_else(|| self.sway_locked(false)),
            Key::Add => self.sway_locked(false),
            Key::Unassign => none()
                .or_else(knob)
                .or_else(|| self.sway_locked(false))
                .or_else(|| {
                    let (owner, param) = spot()?;
                    let none = self.sway_amount(owner, &param).is_none();
                    none.then_some("This knob is not moved by it")
                }),
            Key::Amount(..) => none()
                .or_else(knob)
                .or_else(|| self.sway_locked(false))
                .or_else(|| {
                    let (owner, param) = spot()?;
                    self.sway_refused(owner, &param)
                }),
            _ => none().or_else(|| self.sway_locked(false)),
        }
    }

    // -------------------------------------------------------------- pointer

    /// A press on the row or the page of modulators.
    pub(super) fn sway_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Home => self.by_choice(|a| a.sway_key(Key::Home(1))),
            Part::Chip(id) => {
                if self.sway_id() == Some(id) && self.tab != Tab::Tools(PAGE) && !self.sway.assign {
                    self.sway.id = id;
                    return self.open_modulators();
                }
                self.sway.id = id;
                (self.sway.route, self.sway.step) = (0, 0);
                self.sway.trail.clear();
                self.status = format!(
                    "{} chosen   •   Click again for its page",
                    self.sway_title(id)
                );
                Ok(())
            }
            Part::Handle(id) => {
                let on = self.sway.assign && self.sway_id() == Some(id);
                self.sway.id = id;
                self.sway.assign = on;
                self.sway_key(Key::Assign)
            }
            Part::Scroll(d) => {
                let last = self.sway_row().len().saturating_sub(1) as i32;
                let first = self.sway.first.get() as i32 + d;
                self.sway.first.set(first.clamp(0, last) as usize);
                self.sway.moved = true;
                Ok(())
            }
            Part::Add => self.sway_key(Key::Add),
            Part::Kind => self.by_choice(|a| a.sway_key(Key::Kind(1))),
            Part::Open => self.open_modulators(),
            Part::Line(route) => {
                self.sway.route = route;
                Ok(())
            }
            Part::Switch(route) => {
                self.sway.route = route;
                self.sway_switch(route)
            }
            Part::Drop(route) => self.sway_drop(route),
            Part::Amount(route) => {
                self.sway_ready(false)?;
                self.sway.route = route;
                let m = self.sway_chosen().context(NONE)?;
                let r = m.route(route).context("This route is gone")?;
                self.sway.grab = Some(Grab::Amount {
                    id: m.id,
                    output: r.output,
                    param: r.to.clone(),
                    base: self.now.clone(),
                    from: (x, y),
                    start: r.amount,
                    changed: false,
                });
                Ok(())
            }
            Part::Picture => {
                self.sway_ready(true)?;
                if let Some(why) = self.sway_undrawn() {
                    anyhow::bail!(why);
                }
                self.sway.grab = Some(Grab::Picture {
                    hit,
                    base: self.now.clone(),
                    changed: false,
                    bend: None,
                });
                if self.sway_chosen().is_some_and(Modulator::drawn) {
                    return self.sway_point_press(hit, x, y);
                }
                self.sway_draw(x, y);
                Ok(())
            }
            Part::Cell(route, step) => {
                self.sway_ready(false)?;
                self.sway.route = route;
                self.sway.step = step as usize;
                let m = self.sway_chosen().context(NONE)?;
                let to = m.route(route).context("This route is gone")?.to.clone();
                let same = |r: &&model::Route| r.to == to && r.output == step;
                let start = m.routes.iter().find(same).map_or(0., |r| r.amount);
                self.sway.grab = Some(Grab::Amount {
                    id: m.id,
                    output: step,
                    param: to,
                    base: self.now.clone(),
                    from: (x, y),
                    start,
                    changed: false,
                });
                Ok(())
            }
            Part::Card(..) => {
                self.sway_hold_control(hit, x, y)?;
                Ok(())
            }
        }
    }
    /// While assigning, a knob belongs to the modulator. True if it was one.
    pub(super) fn sway_take(&mut self, hit: Hit, x: f32, y: f32) -> Result<bool> {
        if matches!(hit.action, Sway(_)) {
            return Ok(false);
        }
        self.sway_hold_control(hit, x, y)
    }
    fn sway_hold_control(&mut self, hit: Hit, x: f32, y: f32) -> Result<bool> {
        if !self.sway.assign || !self.sway_strip() {
            return Ok(false);
        }
        let Some((owner, param)) = self.sway_control(hit.action) else {
            return Ok(false);
        };
        if self.sway_owner() != Some(owner) {
            return Ok(false);
        }
        self.sway_ready(false)?;
        if let Some(why) = self.sway_refused(owner, &param) {
            anyhow::bail!(why);
        }
        match hit.action {
            Tool(i) => self.panel.focus = Some(i),
            _ => self.sway.spot = Some(param.clone()),
        }
        self.sway.grab = Some(Grab::Amount {
            id: self.sway_id().context(NONE)?,
            output: self.sway_output(),
            start: self.sway_amount(owner, &param).unwrap_or(0.),
            param,
            base: self.now.clone(),
            from: (x, y),
            changed: false,
        });
        Ok(true)
    }
    pub(super) fn sway_motion(&mut self, x: f32, y: f32) -> bool {
        let slow = if self.midi.roll.mods.shift { 0.2 } else { 1. };
        match &mut self.sway.grab {
            None => return false,
            Some(Grab::Picture { .. }) => self.sway_draw(x, y),
            Some(Grab::Amount {
                id,
                output,
                param,
                from,
                start,
                changed,
                ..
            }) => {
                let way = (x - from.0) + (from.1 - y);
                if !*changed && way.abs() < 3. {
                    return true;
                }
                *changed = true;
                let amount = (*start + way / 155. * slow).clamp(-1., 1.);
                // Whole hundredths, unless it is moved finely.
                let grid = if slow < 1. { 1000. } else { 100. };
                let amount = (amount * grid).round() / grid;
                let (id, output, param) = (*id, *output, param.clone());
                match self.sway_put(id, output, &param, amount) {
                    Ok(()) => self.sway_says(&param),
                    Err(e) => {
                        self.sway.grab = None;
                        self.status = format!("{e:#}");
                    }
                }
            }
        }
        true
    }
    /// Draw in the picture: a point on the pad, the level of a step or stage,
    /// a macro or a button.
    fn sway_draw(&mut self, x: f32, y: f32) {
        let Some(Grab::Picture {
            hit, changed, bend, ..
        }) = &mut self.sway.grab
        else {
            return;
        };
        let bend = *bend;
        let (h, first) = (*hit, !std::mem::replace(changed, true));
        let across = ((x - h.x) / h.w.max(1.)).clamp(0., 1.);
        let up = 1. - ((y - h.y) / h.h.max(1.)).clamp(0., 1.);
        let Some(m) = self.sway_chosen() else { return };
        let count = m.used().max(1);
        let place = ((across * count as f32) as usize).min(count - 1);
        let rows = m.rows();
        match m.kind {
            Kind::Pad => {
                self.sway_set(0, across, Hold::Drag);
                self.sway_set(1, up, Hold::Drag);
            }
            Kind::Macro => self.sway_set(0, up, Hold::Drag),
            Kind::Midi => self.sway_set(3, up, Hold::Drag),
            Kind::Button if first => {
                let v = 1. - m.param(0).round();
                self.sway_set(0, v, Hold::Brief);
            }
            Kind::Button => {}
            Kind::Global => self.sway_knob(up),
            Kind::Select | Kind::Fader => self.sway_set(0, across, Hold::Drag),
            Kind::Blend => {
                self.sway_set(2, across, Hold::Drag);
                let m = self.sway_chosen();
                if m.is_some_and(|m| m.param(1) >= 0.5) {
                    self.sway_set(3, up, Hold::Drag);
                }
            }
            _ if m.drawn() => self.sway_point_drag(across, up, y, bend),
            _ if rows.is_some() => {
                let Some(r) = rows else { return };
                let at = r.head + place * r.each + r.level;
                let v = m.kind.specs()[at].value(up);
                self.sway.step = place;
                self.sway_set(at, v, Hold::Drag);
            }
            _ => {
                if let Some(Grab::Picture { changed, .. }) = &mut self.sway.grab {
                    *changed = false;
                }
            }
        }
    }
    pub(super) fn sway_release(&mut self) -> Result<()> {
        match self.sway.grab.take() {
            None => Ok(()),
            Some(Grab::Amount {
                param,
                base,
                changed: false,
                ..
            }) => {
                // A click is one step up.
                drop(base);
                if !self.sway.assign {
                    return Ok(());
                }
                let owner = self.sway_owner().context(NO_TRACKS)?;
                let fine = self.midi.roll.mods.ctrl;
                self.sway_turn(owner, &param, if fine { FINE } else { STEP })
            }
            Some(Grab::Amount { base, .. } | Grab::Picture { base, .. }) => {
                if self.envelope_writing() && self.armed() {
                    self.let_go();
                    return Ok(());
                }
                if self.now.session.tracks.len() == base.session.tracks.len()
                    && !same(&self.now.session, &base.session)
                {
                    self.commit(base);
                    // What plays has the values already.
                    return self.rebuild();
                }
                Ok(())
            }
        }
    }
    /// Right click. True if it was on something of this.
    pub(super) fn sway_secondary(&mut self, hit: Hit, x: f32, y: f32) -> Result<bool> {
        if let Sway(part) = hit.action {
            match part {
                Part::Home => self.sway_key(Key::Home(-1))?,
                Part::Kind => self.sway_key(Key::Kind(-1))?,
                Part::Chip(id) => {
                    self.sway.id = id;
                    self.sway_key(Key::Power)?;
                }
                Part::Scroll(d) => {
                    return self.sway_press(Part::Scroll(-d), hit, 0., 0.).map(|_| true)
                }
                Part::Amount(route) | Part::Line(route) => {
                    // Back to nothing.
                    self.sway.route = route;
                    let id = self.sway_id().context(NONE)?;
                    self.sway_edit(|all| {
                        let m = all.get_mut(id).context(NONE)?;
                        if let Some(r) = m.routes.iter_mut().find(|r| r.id == route) {
                            r.amount = 0.;
                        }
                        Ok(())
                    })?;
                }
                Part::Picture if self.sway_chosen().is_some_and(Modulator::drawn) => {
                    self.sway_point_erase(hit, x, y)?
                }
                Part::Picture => match self.sway_undrawn() {
                    Some(why) => anyhow::bail!(why),
                    None => self.sway_reset()?,
                },
                Part::Cell(route, step) => self.sway_cell_clear(route, step)?,
                Part::Card(..) => return self.sway_lower(hit),
                part => return self.sway_press(part, hit, 0., 0.).map(|_| true),
            }
            return Ok(true);
        }
        self.sway_lower(hit)
    }
    /// The right button on a knob while assigning.
    fn sway_lower(&mut self, hit: Hit) -> Result<bool> {
        if !self.sway.assign || !self.sway_strip() {
            return Ok(false);
        }
        let Some((owner, param)) = self.sway_control(hit.action) else {
            return Ok(false);
        };
        if self.sway_owner() != Some(owner) {
            return Ok(false);
        }
        let fine = self.midi.roll.mods.ctrl;
        self.sway_turn(owner, &param, if fine { -FINE } else { -STEP })?;
        Ok(true)
    }
    /// Put what the picture sets back to where it began.
    fn sway_reset(&mut self) -> Result<()> {
        let m = self.sway_chosen().context(NONE)?;
        let (id, kind) = (m.id, m.kind);
        if kind == Kind::Global {
            let knob = Param::Global(m.param(0) as u8);
            return self.sway_change(|s, _| auto::write(s, Owner::PROJECT, &knob, 0.));
        }
        let params: Vec<usize> = match (kind, m.rows()) {
            (Kind::Pad, _) => vec![0, 1],
            (Kind::Blend, _) => vec![2, 3],
            (_, Some(r)) => vec![r.head + self.sway_step() * r.each + r.level],
            _ => kind.played().into_iter().collect(),
        };
        self.sway_edit(|all| {
            let m = all.get_mut(id).context(NONE)?;
            for i in params {
                m.params[i] = kind.specs()[i].default;
            }
            Ok(())
        })
    }
}
const NONE: &str = "Add a modulator first";
const SINGLE: &str = "This kind of modulator gives one value only";

/// Whether a parameter belongs to the device that is a modulator's home.
fn beside(home: Home, p: &Param) -> bool {
    match (home, p) {
        // What is on a page of the track and on no device.
        (
            Home::Track,
            Param::Tremolo
            | Param::AutoPan
            | Param::Macro(_)
            | Param::Control(_)
            | Param::Insert { device: 0, .. },
        ) => true,
        (Home::Track, p) => p.strip() || p.envelope(),
        (Home::Notes(id), Param::Notes { effect, .. } | Param::NoteNode { effect, .. }) => {
            *effect == id
        }
        (Home::Instrument | Home::Notes(_), p) => p.played(),
        (Home::Rig, Param::Rig(_) | Param::Edge { .. }) => true,
        (Home::Patch, Param::Node { .. }) => true,
        (Home::Plugin, Param::Plugin { .. }) => true,
        (Home::Player(i), Param::Player { at, .. }) => *at == i,
        (Home::Module(id), Param::Module { module, .. } | Param::Hosted { module, .. }) => {
            *module == id
        }
        (Home::Insert(id), Param::Insert { device, .. }) => *device == id,
        _ => false,
    }
}
/// Whether two sessions with the same tracks and buses have the same modulators
/// everywhere.
fn same(a: &Session, b: &Session) -> bool {
    let mut tracks = (0..a.tracks.len()).map(Owner::Track);
    let buses = a.routing.buses.iter().zip(&b.routing.buses);
    a.globals == b.globals
        && tracks.all(|o| alike(a, b, o))
        && a.routing.master.modulation == b.routing.master.modulation
        && buses.into_iter().all(|(a, b)| a.modulation == b.modulation)
}
/// Every chain of a track, or only the place of a bus.
fn ways(s: &Session, owner: Owner) -> Vec<Path> {
    match owner {
        Owner::Track(i) => {
            let t = s.tracks.get(i);
            t.map_or(vec![], |t| t.lane.walk().iter().map(|x| x.0).collect())
        }
        _ => vec![Path::default()],
    }
}
/// Whether an owner has the same modulators in both, in all of its chains.
fn alike(a: &Session, b: &Session, owner: Owner) -> bool {
    let of = |s| ways(s, owner).into_iter();
    of(a).eq(of(b)) && of(a).all(|way| model::all_in(a, owner, way) == model::all_in(b, owner, way))
}
/// Whether a modulator listens to this controller, bend or pressure.
fn hears(m: &Modulator, w: &Wheel) -> bool {
    m.param(0) as u8 == w.source
        && (w.source != 0 || m.param(1) as u8 == w.number)
        && (m.param(2) == 0. || m.param(2) as u8 == w.channel + 1)
        && (m.port.is_empty() || m.port == w.port)
}
