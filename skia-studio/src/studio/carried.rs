// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that notes and events carry for settings of their track: which of
//! them is shown for the chosen notes or events, and what keys and buttons do
//! to it. The curves themselves are in `session/carried.rs`, the pointer is in
//! `carried/pointer.rs`, the list of settings in `carried/chooser.rs`, and the
//! drawing in `workspace/carried.rs`.
//!
//! The same editor serves the piano roll, where it takes the place of the
//! expression lane, and the editor of events, where it lies over them.
//!
//! One of the chosen notes or events leads: its curve is the one that is edited.
//! An edit goes to every chosen one whose curve for the setting is the same, and
//! leaves the others alone until they are made the same.
//!
//! Where the roll shows several clips, the curves on show are those of the chosen
//! notes in the active layer. Chosen notes of the other layers that can be edited
//! go along with every edit by the same rule. If their clips are on another track
//! they do so for settings that it has by the same name. Notes in locked or
//! hidden layers are never touched. While a key is held or
//! the pointer drags there is only a draft, and its end is one undo step.
use super::{envelope::moved, roll::Area, *};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param, Point, Shape},
        modulation::carried as engine,
    },
    session::{
        carried::{Carry, Change, Trace, MAX_LEN, MAX_POINTS, MAX_TRACES},
        events::Op,
        takes::Place,
        PPQ,
    },
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[path = "carried/chooser.rs"]
mod chooser;
pub use chooser::Finder;
#[path = "carried/pointer.rs"]
mod pointer;
pub use pointer::Canvas;
#[cfg(test)]
#[path = "carried/tests.rs"]
mod tests;

pub const INTRO: &str =
    "Click adds a point, drag moves it   •   A chooses a setting, Esc gives the keys back";
const NONE: &str = "Choose a setting for the curve first";
const NOBODY: &str = "Select notes or events first";

/// Values that are turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dial {
    /// How far the top of the curve moves the setting.
    Amount,
    /// Where it holds or starts over.
    Length,
    Value,
    Bend,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    // Only what is shown or chosen.
    /// Show the curves, or put them away.
    Open,
    Escape,
    Help,
    /// The next setting that the chosen ones have a curve for.
    Trace(i8),
    /// Choose the next point, or one more.
    Step(i8),
    Extend(i8),
    All,
    Copy,
    /// The list of settings, and a control that is about to be moved.
    Choose,
    Learn,
    // Steps that go on while the key is held. True is a small one.
    Shift(i8, bool),
    Raise(i8, bool),
    Turn(Dial, i8, bool),
    // Whole edits.
    Add,
    Delete,
    Shape(i8),
    Figure(i8),
    Clock,
    Loop,
    Steady,
    Same,
    Paste,
    /// Remove this curve, or all of them.
    Drop,
    Clear,
}
impl Key {
    pub fn views(self) -> bool {
        use Key::*;
        matches!(
            self,
            Open | Escape | Help | Trace(_) | Step(_) | Extend(_) | All | Copy | Choose | Learn
        )
    }
    fn held(self) -> bool {
        matches!(self, Self::Shift(..) | Self::Raise(..) | Self::Turn(..))
    }
    fn repeats(self) -> bool {
        self.held() || matches!(self, Self::Step(_) | Self::Extend(_) | Self::Trace(_))
    }
}
/// Areas that take the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Where the curves are drawn.
    Area,
    /// A curve in the list, by its number.
    Trace(u8),
    Knob(Dial),
    Do(Key),
    /// A setting in the list to choose from, more of them, and the list.
    Pick(u16),
    Turn(i16),
    List,
}

/// Ready-made curves, as places along the length and values.
type Figure = &'static [(f64, f32, Shape)];
const FIGURES: [(&str, Figure); 7] = {
    const L: Shape = Shape::Linear;
    const H: Shape = Shape::Hold;
    const S: Shape = Shape::Smooth(0.5, 0., 1.);
    [
        ("Flat", &[(0., 0.5, L)]),
        ("Rise", &[(0., 0.5, L), (1., 1., L)]),
        ("Fall", &[(0., 1., L), (1., 0.5, L)]),
        ("Hill", &[(0., 0.5, S), (0.5, 1., S), (1., 0.5, L)]),
        ("Dip", &[(0., 0.5, S), (0.5, 0., S), (1., 0.5, L)]),
        ("Pulse", &[(0., 1., H), (0.5, 0., H)]),
        ("Wave", &[(0., 0.5, S), (0.25, 1., S), (0.75, 0., S), (1., 0.5, L)]),
    ]
};
fn figure(k: usize, len: u64) -> Vec<Point> {
    let all = FIGURES[k].1.iter();
    let at = |x: f64| (x * len as f64).round() as u64;
    let mut out: Vec<Point> = all.map(|p| Point::new(at(p.0), p.1, p.2)).collect();
    // A very short curve has no room for all of them.
    out.dedup_by_key(|p| p.at);
    out
}
/// The name of a ready-made curve, if it is one.
pub fn figure_of(t: &Trace) -> Option<usize> {
    (0..FIGURES.len()).find(|k| figure(*k, t.len) == t.points)
}
pub fn figure_name(t: &Trace) -> &'static str {
    figure_of(t).map_or("Drawn", |k| FIGURES[k].0)
}
pub fn shape_name(s: Shape) -> &'static str {
    match s {
        Shape::Hold => "Hold",
        Shape::Linear => "Linear",
        Shape::Curve(_) => "Curve",
        Shape::Smooth(..) => "S-shape",
    }
}

/// A chosen note or event, on the axis that its editor has: ticks in the piano
/// roll, and frames of the clip's content in the editor of events.
#[derive(Clone, Copy, Debug)]
pub struct Holder {
    /// Its number among the notes or events.
    pub index: usize,
    pub from: f64,
    pub to: f64,
    pub carry: Carry,
    /// How much of the axis a tick and a frame are.
    per: [f64; 2],
}
impl Holder {
    fn unit(&self, t: &Trace) -> f64 {
        self.per[usize::from(t.seconds)]
    }
    /// How far into the curve it begins, on the clock of that.
    pub fn begun(&self, t: &Trace) -> f64 {
        t.time(self.carry.place())
    }
    /// Where on the axis a time of the curve is.
    pub fn place(&self, t: &Trace, time: f64) -> f64 {
        self.from + (time - self.begun(t)) * self.unit(t)
    }
    /// The time of the curve at a place.
    pub fn time(&self, t: &Trace, at: f64) -> f64 {
        self.begun(t) + (at - self.from) / self.unit(t)
    }
}
/// What the editor shows.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// The chosen notes or events, in their order. Of several clips on the roll
    /// only those in the active one.
    pub all: Vec<Holder>,
    /// Those that the shown curve belongs to, by their place in `all`. The
    /// first one leads.
    pub same: Vec<usize>,
    /// The curve that is edited, as it stands now.
    pub trace: Option<Trace>,
    /// Every setting that any of them has a curve for.
    pub list: Vec<Param>,
}
impl Shown {
    pub fn lead(&self) -> Option<&Holder> {
        self.all.get(*self.same.first()?)
    }
    /// The curve that one of them has for the shown setting.
    pub fn of(&self, k: usize) -> Option<&Trace> {
        let now = self.trace.as_ref()?;
        match self.same.contains(&k) {
            true => Some(now),
            false => self.all[k].carry.trace(&now.to),
        }
    }
}
/// The next control that is moved gets a curve. This is what was moved last, and
/// what the curve is for, which stays so while another page is open.
#[derive(Clone)]
struct Learn {
    before: Option<(Owner, Param)>,
    track: usize,
    slot: Option<(usize, usize)>,
    picks: Vec<usize>,
}
/// Settings that notes and events of a track move, and how far.
type Moved = Rc<Vec<(Param, f32)>>;

/// The state of the editor.
#[derive(Default)]
pub struct Desk {
    /// The piano roll shows curves in place of the expression lane.
    pub open: bool,
    /// Its keys go before those of the page.
    pub focus: bool,
    pub help: bool,
    /// The setting whose curve is shown, and the note or event that leads.
    to: Option<Param>,
    lead: Option<usize>,
    /// Chosen points, by their times.
    pub chosen: Vec<u64>,
    copied: Option<Carry>,
    pub finder: Option<Finder>,
    learn: Option<Learn>,
    grab: Option<pointer::Grab>,
    held: Option<Key>,
    /// The curve before a gesture, and what has become of it.
    draft: Option<(Trace, Trace)>,
    /// The chosen points before a gesture, and how far a held key has brought
    /// them.
    kept: Vec<u64>,
    gone: (i64, f32),
    moved: RefCell<(u64, HashMap<usize, Moved>)>,
}
impl Desk {
    pub fn learning(&self) -> bool {
        self.learn.is_some()
    }
    /// Corners of a frame around points.
    pub fn frame(&self) -> Option<[(f32, f32); 2]> {
        self.grab.as_ref().and_then(pointer::Grab::frame)
    }
    pub fn copies(&self) -> usize {
        self.copied.map_or(0, |c| c.traces().len())
    }
}

/// A curve that ends elsewhere. Points behind that are cut off.
fn resized(t: &Trace, len: u64) -> Trace {
    let mut t = t.clone();
    t.len = len.clamp(1, MAX_LEN);
    if t.points.last().is_some_and(|p| p.at > t.len) {
        auto::cut(&mut t.points, t.len);
        t.points.retain(|p| p.at <= t.len);
    }
    t
}

impl Studio {
    // ------------------------------------------------------- what is shown

    pub fn carried_desk(&self) -> &Desk {
        &self.carried
    }
    /// The editor of events has the curves on show.
    fn carried_events(&self) -> bool {
        self.events_shown() && self.events.panel == events::Side::Curves
    }
    /// Whether the curves are on show.
    pub fn carried_shown(&self) -> bool {
        self.carried_events() || self.carried.open && self.roll_ready()
    }
    /// They have the keys.
    pub(super) fn carried_focused(&self) -> bool {
        self.carried.focus && self.carried_shown() && !self.arrange.focus && !self.inspector.focus
    }
    /// The track that the chosen notes or events are on.
    fn carried_track(&self) -> usize {
        self.now.track
    }
    /// The chosen notes or events.
    fn carried_all(&self) -> Vec<Holder> {
        if self.roll_ready() {
            let roll = &self.midi.roll;
            let frame = PPQ as f64 / roll.bpm.beat();
            let one = |i: usize| {
                let n = roll.shown(i);
                Holder {
                    index: i,
                    from: f64::from(n.tick),
                    to: f64::from(n.tick + n.len),
                    carry: n.expression.carry,
                    per: [1., frame],
                }
            };
            let own = roll.deck().own;
            let mine = |i: &usize| !roll.layered() || roll.notes()[*i].ops.layer == own;
            return roll.feel_notes().into_iter().filter(mine).map(one).collect();
        }
        let Ok(s) = self.events_scene().map_err(drop) else {
            return vec![];
        };
        if !self.events_shown() {
            return vec![];
        }
        let picks = self.events.picks.iter();
        let one = |k: &usize| {
            let e = s.events().get(*k)?;
            let bpm = match s.place {
                Place::Slot(_) => self.now.session.bpm,
                Place::Clip(_) => {
                    let at = (s.zero() + e.start as i64).max(0) as u64;
                    self.now.session.bpm_at(at)
                }
            };
            Some(Holder {
                index: *k,
                from: e.start as f64,
                to: e.end() as f64,
                carry: e.carry(),
                per: [bpm.beat() / PPQ as f64, 1.],
            })
        };
        picks.filter_map(one).collect()
    }
    /// Chosen notes in other layers that an edit of these settings goes to as
    /// well, by their numbers, with what they carry.
    fn carried_along(&self, to: &[&Param]) -> Vec<(usize, Carry)> {
        let roll = &self.midi.roll;
        if !self.roll_ready() || !roll.layered() {
            return vec![];
        }
        let (s, deck) = (&self.now.session, roll.deck());
        let here = Owner::Track(self.carried_track());
        let mut known: HashMap<usize, bool> = HashMap::new();
        let mut has = |track: usize| {
            *known.entry(track).or_insert_with(|| {
                let there = Owner::Track(track);
                there == here
                    || to.iter().all(|p| {
                        let name = |o| auto::info(s, o, p).map(|i| i.label());
                        name(there).is_some()
                            && name(there) == name(here)
                            && engine::refusal(s, there, p).is_none()
                    })
            })
        };
        let all = roll.feel_notes().into_iter().filter_map(|i| {
            let n = &roll.notes()[i];
            let card = deck.card(n.ops.layer).filter(|c| c.open)?;
            let goes = n.ops.layer != deck.own && has(card.track);
            goes.then_some((i, n.expression.carry))
        });
        all.collect()
    }
    /// Everything that the editor shows.
    pub fn carried(&self) -> Shown {
        let desk = &self.carried;
        let all = self.carried_all();
        let mut list: Vec<Param> = vec![];
        let mut last = Carry::default();
        for h in all.iter().filter(|h| {
            let new = h.carry != last;
            last = h.carry;
            new
        }) {
            for t in h.carry.traces() {
                if !list.contains(&t.to) {
                    list.push(t.to.clone());
                }
            }
        }
        let to = desk.to.as_ref().filter(|to| list.contains(to)).or(list.first());
        let mut out = Shown {
            all,
            list: vec![],
            ..Shown::default()
        };
        if let Some(to) = to {
            let has = |h: &Holder| h.carry.trace(to);
            let own = |h: &&Holder| Some(h.index) == desk.lead && has(h).is_some();
            let lead = out.all.iter().find(own).or_else(|| out.all.iter().find(|h| has(h).is_some()));
            if let Some((lead, t)) = lead.and_then(|h| Some((h.index, has(h)?))) {
                let equal = |h: &Holder| has(h).is_some_and(|x| std::ptr::eq(x, t) || x == t);
                let same = out.all.iter().enumerate().filter(|(_, h)| equal(h));
                let mut same: Vec<usize> = same.map(|(k, _)| k).collect();
                same.sort_by_key(|k| out.all[*k].index != lead);
                let draft = desk.draft.as_ref().filter(|d| d.0 == *t);
                out.trace = Some(draft.map_or(t, |d| &d.1).clone());
                out.same = same;
            }
        }
        out.list = list;
        out
    }
    /// What a setting is called, and what it shows at a value.
    pub fn carried_name(&self, to: &Param, label: &str) -> (String, Option<auto::Info>) {
        let owner = Owner::Track(self.carried_track());
        let info = auto::info(&self.now.session, owner, to);
        let name = match (&info, label) {
            (Some(i), _) => i.label(),
            (None, "") => say("A setting that is gone").into(),
            (None, label) => label.into(),
        };
        (name, info)
    }
    /// What the bottom and the top of a curve come to, where its setting is
    /// now.
    pub fn carried_ends(&self, t: &Trace) -> Option<[String; 2]> {
        let owner = Owner::Track(self.carried_track());
        let scale = auto::info(&self.now.session, owner, &t.to)?.scale;
        let rest = self.curve_now(owner, &t.to);
        let rest = rest.or_else(|| auto::read(&self.now.session, owner, &t.to))?;
        Some([-1., 1.].map(|way| scale.show((rest + way * t.amount).clamp(0., 1.))))
    }
    /// Settings of a track that its notes and events move, in the order that
    /// the engine has them in, and how far they go.
    pub(super) fn carried_moved(&self, track: usize) -> Moved {
        let mut known = self.carried.moved.borrow_mut();
        if known.0 != self.now.id {
            *known = (self.now.id, HashMap::new());
        }
        let find = || {
            let s = &self.now.session;
            if s.tracks.get(track).is_none_or(|t| t.lane.carries().next().is_none()) {
                return Rc::default();
            }
            Rc::new(engine::settings(s, Owner::Track(track)))
        };
        known.1.entry(track).or_insert_with(find).clone()
    }

    // --------------------------------------------------------------- edits

    /// Why the curves cannot be shown now.
    pub(super) fn carried_ways_refusal(&self) -> Option<&'static str> {
        let some = self.roll_ready() || self.events_shown() || self.events_focused();
        (!some).then_some("Open Notes on notes or on the events of a clip first")
    }
    pub(super) fn carried_refusal(&self, k: Key) -> Option<&'static str> {
        if let Some(why) = self.carried_ways_refusal() {
            return Some(why);
        }
        if !k.views() {
            if self.live.running {
                return Some(commands::LIVE);
            }
            if self.capturing() {
                return Some(commands::TAKING);
            }
        }
        if matches!(k, Key::Open | Key::Escape | Key::Help) {
            return None;
        }
        let shown = self.carried();
        if shown.all.is_empty() {
            return Some(NOBODY);
        }
        let any = shown.all.iter().any(|h| !h.carry.is_empty());
        let chosen = shown.trace.as_ref().is_some_and(|t| t.points.iter().any(|p| self.carried.chosen.contains(&p.at)));
        match k {
            Key::Choose | Key::Learn => None,
            Key::Paste => {
                let some = self.carried.copied.is_some();
                (!some).then_some("Copy the curves of a note or event first")
            }
            Key::Clear | Key::Copy | Key::Steady => (!any).then_some(NONE),
            _ if shown.trace.is_none() => Some(NONE),
            Key::Same
                if shown.same.len() == shown.all.len()
                    && shown.trace.iter().all(|t| {
                        let along = self.carried_along(&[&t.to]);
                        along.iter().all(|(_, c)| c.trace(&t.to) == Some(t))
                    }) =>
            {
                Some(match shown.all.len() {
                    1 => "Select several notes or events first",
                    _ => "All of them have this curve",
                })
            }
            Key::Shift(..) | Key::Raise(..) | Key::Delete | Key::Turn(Dial::Value | Dial::Bend, ..) => {
                (!chosen).then_some("Choose a point first")
            }
            _ => None,
        }
    }
    /// Give some of the chosen ones other curves, as one undo step.
    pub(super) fn carried_give(&mut self, who: &[usize], change: Change, done: String) -> Result<()> {
        ensure!(!who.is_empty(), NOBODY);
        if self.roll_ready() {
            let edit = self.midi.roll.carry(who, &change, done.clone())?;
            self.roll_apply(edit.context("That changes nothing")?)?;
        } else {
            let s = self.events_scene()?;
            let new = who.iter().filter_map(|k| s.events().get(*k)).map(|e| change.on(e.carry()));
            // Refuse before anything is touched.
            new.collect::<Result<Vec<_>>>()?;
            let picks = self.events.picks.clone();
            self.events_run(vec![(who.to_vec(), Op::Carry(change))], "Changing curves", done.clone())?;
            self.events.picks = picks;
        }
        self.status = said!("{done}   •   Ctrl+Z to undo", done);
        Ok(())
    }
    /// Put a curve in the place of the one that is shown.
    fn carried_put(&mut self, t: Trace, done: String) -> Result<()> {
        let shown = self.carried();
        let mut who: Vec<usize> = shown.same.iter().map(|k| shown.all[*k].index).collect();
        let old = shown.lead().and_then(|h| h.carry.trace(&t.to));
        let along = self.carried_along(&[&t.to]).into_iter();
        let along = along.filter(|(_, c)| old.is_some() && c.trace(&t.to) == old);
        who.extend(along.map(|(i, _)| i));
        self.carried_give(&who, Change::Put(t), done)
    }
    /// A new curve for a setting, for every chosen one that has none.
    pub(super) fn carried_new(&mut self, owner: Owner, to: Param) -> Result<()> {
        let track = Owner::Track(self.carried_track());
        ensure!(
            owner.host() == track,
            "A note or event moves settings of its own track only"
        );
        let s = &self.now.session;
        let name = auto::info(s, track, &to).context("This setting is gone")?.label();
        if let Some(why) = engine::refusal(s, track, &to) {
            bail!(why);
        }
        let shown = self.carried();
        let lead = shown.all.first().context(NOBODY)?;
        self.carried.to = Some(to.clone());
        self.carried.chosen.clear();
        self.carried.lead = None;
        let without = shown.all.iter().filter(|h| h.carry.trace(&to).is_none());
        let mut who: Vec<usize> = without.map(|h| h.index).collect();
        let along = self.carried_along(&[&to]).into_iter();
        who.extend(along.filter(|(_, c)| c.trace(&to).is_none()).map(|(i, _)| i));
        if who.is_empty() {
            self.status = said!("{name}   •   {INTRO}", name, INTRO);
            return Ok(());
        }
        // Those that are there already set an example.
        let old = shown.all.iter().find_map(|h| h.carry.trace(&to));
        let new = match old {
            Some(t) => t.clone(),
            None => {
                let mut t = Trace::new(to.clone(), auto::label(s, track, &to).unwrap_or_default());
                let len = (lead.to - lead.from) / lead.per[0];
                t.len = (len.round() as u64).clamp(1, MAX_LEN);
                t
            }
        };
        let count = who.len();
        self.carried_give(&who, Change::Put(new), told!("Curve for {name} on {carried_count}", name, carried_count = self.carried_count(count)))
    }
    /// So many notes or events.
    fn carried_count(&self, n: usize) -> String {
        match (self.roll_ready(), n) {
            (true, n) => roll::plural(n),
            (_, 1) => say("1 event").into(),
            (_, n) => told!("{n} events", n),
        }
    }
    /// The curve that is shown and those of its points that are chosen.
    fn carried_picked(&self) -> Result<(Trace, Vec<u64>)> {
        let t = self.carried().trace.context(NONE)?;
        let there = |at: &u64| t.points.iter().any(|p| p.at == *at);
        let chosen: Vec<u64> = self.carried.chosen.iter().copied().filter(there).collect();
        Ok((t, chosen))
    }

    // ---------------------------------------------------------------- keys

    pub fn carried_key(&mut self, k: Key, repeat: bool) -> Result<()> {
        if repeat && !k.repeats() {
            return Ok(());
        }
        self.carried_step(k)
    }
    /// Run a command from a button or the palette, as one complete edit.
    pub(super) fn carried_command(&mut self, k: Key) -> Result<()> {
        self.carried_step(k)?;
        self.carried_key_up()
    }
    pub(super) fn carried_key_up(&mut self) -> Result<()> {
        match self.carried.held.take() {
            Some(_) => self.carried_done(),
            None => Ok(()),
        }
    }
    /// Whatever is under way comes to its end.
    pub(super) fn carried_release(&mut self) -> Result<()> {
        self.carried.held = None;
        self.carried_let_go();
        self.carried_done()
    }
    /// Keep what the gesture has made of the curve.
    fn carried_done(&mut self) -> Result<()> {
        let Some((before, now)) = self.carried.draft.take() else {
            return Ok(());
        };
        let now = thinned(&before, now);
        if before == now {
            return Ok(());
        }
        let (name, _) = self.carried_name(&now.to, &now.label);
        let there = |at: &u64| now.points.iter().any(|p| p.at == *at);
        self.carried.chosen.retain(there);
        self.carried_put(now, told!("Curve for {name} changed", name))
    }
    /// Go on with the curve that is being changed.
    fn carried_draw(&mut self, t: Trace) {
        match &mut self.carried.draft {
            Some(d) => d.1 = t,
            None => {
                if let Some(before) = self.carried().trace {
                    self.carried.draft = Some((before, t));
                }
            }
        }
    }
    fn carried_step(&mut self, k: Key) -> Result<()> {
        if k == Key::Escape {
            return self.carried_escape();
        }
        // The pointer owns the curve until it lets go.
        if self.carried.grab.is_some() {
            return Ok(());
        }
        let goes_on = |old: Key| match (old, k) {
            (Key::Turn(a, ..), Key::Turn(b, ..)) => a == b,
            _ => std::mem::discriminant(&old) == std::mem::discriminant(&k),
        };
        if self.carried.held.is_some_and(|h| !goes_on(h)) {
            self.carried_key_up()?;
        }
        if self.carried.held.is_none() {
            self.release()?;
            self.roll_sync();
            self.carried.kept.clone_from(&self.carried.chosen);
            self.carried.gone = (0, 0.);
        }
        if let Some(why) = self.carried_refusal(k) {
            bail!(why);
        }
        if k.held() {
            self.finish_write();
            self.carried_turn(k)?;
            self.carried.held = Some(k);
            return Ok(());
        }
        self.carried_do(k)
    }
    /// One step of a key that may be held.
    fn carried_turn(&mut self, k: Key) -> Result<()> {
        let t = self.carried().trace.context(NONE)?;
        match k {
            Key::Shift(..) | Key::Raise(..) => {
                // From where they were, so that they pass over others unharmed.
                let before = self.carried.draft.as_ref().map_or(&t, |d| &d.0).clone();
                let there = |at: &u64| before.points.iter().any(|p| p.at == *at);
                let mut chosen = self.carried.kept.clone();
                chosen.retain(there);
                let (mut dt, mut up) = self.carried.gone;
                match k {
                    Key::Shift(d, fine) => {
                        dt += i64::from(d) * self.carried_unit(&t, fine) as i64;
                    }
                    Key::Raise(d, fine) => up += f32::from(d) * if fine { 0.001 } else { 0.01 },
                    _ => {}
                }
                let mut t = before;
                self.carried.gone = self.carried_carry(&mut t, &chosen, dt, up);
                self.carried_draw(t);
                self.carried_say();
            }
            Key::Turn(dial, d, fine) => {
                let by = f32::from(d) * if fine { 1. } else { 5. };
                self.carried_dial(dial, &t, by)?;
            }
            _ => {}
        }
        Ok(())
    }
    /// A small or large step in time, on the clock of the curve.
    fn carried_unit(&self, t: &Trace, fine: bool) -> u64 {
        match (t.seconds, fine) {
            (true, true) => 48,
            (true, false) => 480,
            (false, true) => 5,
            (false, false) if self.roll_ready() => u64::from(self.midi.roll.grid.max(1)),
            (false, false) => (self.wave.grid_beats() * PPQ as f64).round().max(1.) as u64,
        }
    }
    /// Move chosen points together. They stop at the ends. How far they came.
    fn carried_carry(&mut self, t: &mut Trace, chosen: &[u64], dt: i64, up: f32) -> (i64, f32) {
        let first = chosen.iter().copied().min().unwrap_or(0) as i64;
        let last = chosen.iter().copied().max().unwrap_or(0) as i64;
        let dt = dt.clamp(-first, t.len as i64 - last);
        let all = t.points.iter().filter(|p| chosen.contains(&p.at)).map(|p| p.value);
        let (low, high) = all.fold((1f32, 0f32), |m, v| (m.0.min(v), m.1.max(v)));
        let up = up.clamp(-high, 1. - low);
        let (points, times) = moved(&t.points, chosen, |p| Point {
            at: (p.at as i64 + dt) as u64,
            value: (p.value + up).clamp(0., 1.),
            ..*p
        });
        t.points = points;
        self.carried.chosen = times;
        (dt, up)
    }
    /// A value turned by some hundredths, from what it was in `from`.
    fn carried_dial(&mut self, dial: Dial, from: &Trace, by: f32) -> Result<()> {
        let mut t = from.clone();
        match dial {
            Dial::Amount => {
                t.amount = ((from.amount * 100. + by).round() / 100.).clamp(-1., 1.);
                let ends = self.carried_ends(&t);
                self.status = match ends {
                    Some([low, high]) => said!("Amount {amount_name}   •   from {low} to {high}", amount_name = amount_name(t.amount), low, high),
                    None => said!("Amount {amount_name}", amount_name = amount_name(t.amount)),
                };
            }
            Dial::Length => {
                // A step is one of the grid, and a small one a fifth of that.
                let unit = self.carried_unit(&t, false) as f64;
                let len = from.len as f64 + f64::from(by) / 5. * unit;
                t = resized(from, len.round().max(1.) as u64);
                self.status = said!("The curve is {length_name} long", length_name = length_name(&t));
            }
            Dial::Value | Dial::Bend => {
                let chosen = self.carried.chosen.clone();
                let some = |p: &Point| chosen.contains(&p.at);
                ensure!(t.points.iter().any(some), "Choose a point first");
                for p in t.points.iter_mut().filter(|p| some(p)) {
                    match dial {
                        Dial::Value => p.value = (p.value + by / 200.).clamp(0., 1.),
                        _ => p.shape = p.shape.turn(by / 100.),
                    }
                }
            }
        }
        self.carried_draw(t);
        if matches!(dial, Dial::Value | Dial::Bend) {
            self.carried_say();
        }
        Ok(())
    }
    /// Say where the chosen point is.
    fn carried_say(&mut self) {
        let Ok((t, chosen)) = self.carried_picked() else { return };
        let Some(p) = t.points.iter().find(|p| Some(&p.at) == chosen.first()) else {
            return;
        };
        let more = match chosen.len() {
            1 => String::new(),
            n => told!("{n} points, first at ", n),
        };
        let shift = (p.value * 2. - 1.) * t.amount;
        let shape = match p.shape {
            Shape::Linear => String::new(),
            s => told!("   •   {shape_name}", shape_name = shape_name(s)),
        };
        self.status = said!("{more}{time_name}   •   {amount_name}{shape}", more, time_name = time_name(&t, p.at), amount_name = amount_name(shift), shape);
    }
    /// The chosen note or event whose curve has the keys, in words.
    fn carried_tell(&mut self) {
        let shown = self.carried();
        let desk = &self.carried;
        self.status = match &shown.trace {
            None if shown.all.is_empty() => NOBODY.into(),
            // Without the keys here, A is a key of the notes or events.
            None if desk.focus => say("No event curves yet   •   A chooses a setting for one").into(),
            None => say("No event curves yet   •   The button Add chooses a setting for one").into(),
            Some(t) => {
                let (name, _) = self.carried_name(&t.to, &t.label);
                let at = shown.list.iter().position(|p| *p == t.to).unwrap_or(0) + 1;
                let who = self.carried_count(shown.same.len());
                let key = if desk.focus { "" } else { "   •   click it for its keys" };
                said!("{name}   •   curve {at} of {list} on {who}{key}", name, at, list = shown.list.len(), who, key)
            }
        };
    }
    fn carried_do(&mut self, k: Key) -> Result<()> {
        match k {
            Key::Open => return self.carried_open(),
            Key::Help => {
                self.carried.help ^= true;
                self.carried.focus = true;
            }
            Key::Trace(d) => {
                let shown = self.carried();
                let now = shown.trace.context(NONE)?.to;
                let at = shown.list.iter().position(|p| *p == now).unwrap_or(0) as i32;
                let next = (at + i32::from(d)).rem_euclid(shown.list.len() as i32) as usize;
                self.carried.to = Some(shown.list[next].clone());
                self.carried.chosen.clear();
                self.carried_tell();
            }
            Key::Step(d) | Key::Extend(d) => {
                let (t, chosen) = self.carried_picked()?;
                let from = match d > 0 {
                    true => chosen.iter().max(),
                    false => chosen.iter().min(),
                };
                let next = match (from, d > 0) {
                    (Some(from), true) => t.points.iter().find(|p| p.at > *from),
                    (Some(from), false) => t.points.iter().rfind(|p| p.at < *from),
                    (None, true) => t.points.first(),
                    (None, false) => t.points.last(),
                };
                let end = if d > 0 { t.points.last() } else { t.points.first() };
                let at = next.or(end).map_or(0, |p| p.at);
                if !matches!(k, Key::Extend(_)) {
                    self.carried.chosen.clear();
                }
                if !self.carried.chosen.contains(&at) {
                    self.carried.chosen.push(at);
                    self.carried.chosen.sort_unstable();
                }
                self.carried_say();
            }
            Key::All => {
                let (t, _) = self.carried_picked()?;
                self.carried.chosen = t.points.iter().map(|p| p.at).collect();
                self.carried_say();
            }
            Key::Copy => {
                let shown = self.carried();
                let lead = shown.lead().or(shown.all.iter().find(|h| !h.carry.is_empty()));
                let c = lead.context(NONE)?.carry;
                // From its start, whatever was cut off here.
                self.carried.copied = Some(Carry::new(c.traces().to_vec(), c.steady())?);
                let count = c.traces().len();
                self.status = counted!(
                    count,
                    "Copied {n} curve   •   Choose notes or events and paste",
                    "Copied {n} curves   •   Choose notes or events and paste"
                ).into();
            }
            Key::Choose => return self.carried_choose(),
            Key::Learn => {
                if self.carried_unlearn() {
                    self.status = say("No control is waited for").into();
                    return Ok(());
                }
                self.carried.learn = Some(Learn {
                    before: self.arrange.strands.touched.take(),
                    track: self.carried_track(),
                    slot: self.events.slot,
                    picks: self.events.picks.clone(),
                });
                self.status = say("Move the control you mean, on any page of this track   •   Again to cancel").into();
            }
            Key::Add => {
                let (mut t, chosen) = self.carried_picked()?;
                ensure!(t.points.len() < MAX_POINTS, "This curve is full");
                // Halfway from the chosen point to the next one, or to the end.
                let all = &t.points;
                let from = chosen.last().copied().unwrap_or(all[all.len() - 1].at);
                let next = all.iter().find(|p| p.at > from).map_or(t.len, |p| p.at);
                let at = from + (next - from) / 2;
                let at = if next == t.len && all.iter().all(|p| p.at != next) { next } else { at };
                ensure!(all.iter().all(|p| p.at != at), "There is no room for another point here");
                auto::cut(&mut t.points, at);
                self.carried.chosen = vec![at];
                self.carried_put(t, say("Point added").into())?;
            }
            Key::Delete => {
                let (mut t, chosen) = self.carried_picked()?;
                t.points.retain(|p| !chosen.contains(&p.at));
                ensure!(!t.points.is_empty(), "A curve keeps one point. Remove the curve instead");
                self.carried.chosen.clear();
                self.carried_put(t, say("Points removed").into())?;
            }
            Key::Shape(d) => {
                let (mut t, chosen) = self.carried_picked()?;
                let kinds = [Shape::Linear, Shape::Hold, Shape::Curve(0.5), Shape::Smooth(0.5, 0., 1.)];
                let some = |p: &Point| chosen.is_empty() || chosen.contains(&p.at);
                let now = t.points.iter().find(|p| some(p)).map(|p| shape_name(p.shape));
                let at = kinds.iter().position(|k| Some(shape_name(*k)) == now).unwrap_or(0);
                let next = kinds[(at as i32 + i32::from(d)).rem_euclid(4) as usize];
                t.points.iter_mut().filter(|p| some(p)).for_each(|p| p.shape = next);
                self.carried_put(t, told!("Shape: {shape_name}", shape_name = shape_name(next)))?;
            }
            Key::Figure(d) => {
                let (mut t, _) = self.carried_picked()?;
                let count = FIGURES.len() as i32;
                let next = match figure_of(&t) {
                    Some(k) => (k as i32 + i32::from(d)).rem_euclid(count) as usize,
                    None => 1,
                };
                t.points = figure(next, t.len);
                self.carried.chosen.clear();
                self.carried_put(t, told!("Curve: {what}", what = FIGURES[next].0))?;
            }
            Key::Clock => {
                let shown = self.carried();
                let lead = *shown.lead().context(NONE)?;
                let mut t = shown.trace.context(NONE)?;
                // It keeps its place under the note as well as it can.
                let by = lead.per[usize::from(t.seconds)] / lead.per[usize::from(!t.seconds)];
                let to = |x: u64| (x as f64 * by).round() as u64;
                t.seconds ^= true;
                t.len = to(t.len).clamp(1, MAX_LEN);
                t.points.iter_mut().for_each(|p| p.at = to(p.at).min(t.len));
                t.points.dedup_by_key(|p| p.at);
                self.carried.chosen.clear();
                let done = match t.seconds {
                    true => "The curve runs in seconds, whatever the tempo",
                    false => "The curve runs in beats and follows the tempo",
                };
                self.carried_put(t, say(done).into())?;
            }
            Key::Loop => {
                let mut t = self.carried().trace.context(NONE)?;
                t.loops ^= true;
                let done = match t.loops {
                    true => "The curve starts over at its end",
                    false => "The curve holds its last value",
                };
                self.carried_put(t, say(done).into())?;
            }
            Key::Steady => {
                let shown = self.carried();
                let some = shown.lead().or(shown.all.iter().find(|h| !h.carry.is_empty()));
                let on = !some.context(NONE)?.carry.steady();
                let who = shown.all.iter().filter(|h| !h.carry.is_empty());
                let mut who: Vec<usize> = who.map(|h| h.index).collect();
                let along = self.carried_along(&[]).into_iter();
                who.extend(along.filter(|(_, c)| !c.is_empty()).map(|(i, _)| i));
                let done = match on {
                    true => "Repeats go on in the curves",
                    false => "Every repeat starts the curves over",
                };
                self.carried_give(&who, Change::Steady(on), say(done).into())?;
            }
            Key::Same => {
                let shown = self.carried();
                let t = shown.trace.context(NONE)?;
                let mut who: Vec<usize> = shown.all.iter().map(|h| h.index).collect();
                who.extend(self.carried_along(&[&t.to]).into_iter().map(|(i, _)| i));
                let (name, _) = self.carried_name(&t.to, &t.label);
                let done = told!("The same curve for {name} on {carried_count}", name, carried_count = self.carried_count(who.len()));
                self.carried_give(&who, Change::Put(t), done)?;
            }
            Key::Paste => {
                let c = self.carried.copied.context("Copy the curves of a note or event first")?;
                let owner = Owner::Track(self.carried_track());
                let s = &self.now.session;
                let known = c.traces().iter().filter(|t| {
                    auto::info(s, owner, &t.to).is_some() && engine::refusal(s, owner, &t.to).is_none()
                });
                let known: Vec<Trace> = known.cloned().collect();
                ensure!(!known.is_empty(), "This track has none of the settings that were copied");
                let gone = c.traces().len() - known.len();
                let c = Carry::new(known, c.steady())?;
                let mut who: Vec<usize> = self.carried().all.iter().map(|h| h.index).collect();
                let to: Vec<&Param> = c.traces().iter().map(|t| &t.to).collect();
                who.extend(self.carried_along(&to).into_iter().map(|(i, _)| i));
                let on = self.carried_count(who.len());
                let left = match gone {
                    0 => String::new(),
                    n => told!(", {n} left out that this track has no setting for", n),
                };
                self.carried.chosen.clear();
                self.carried_give(&who, Change::All(c), told!("Curves pasted on {on}{left}", on, left))?;
            }
            Key::Drop => {
                let shown = self.carried();
                let t = shown.trace.context(NONE)?;
                let (name, _) = self.carried_name(&t.to, &t.label);
                let who = shown.all.iter().filter(|h| h.carry.trace(&t.to).is_some());
                let mut who: Vec<usize> = who.map(|h| h.index).collect();
                let along = self.carried_along(&[&t.to]).into_iter();
                who.extend(along.filter(|(_, c)| c.trace(&t.to).is_some()).map(|(i, _)| i));
                self.carried.chosen.clear();
                self.carried_give(&who, Change::Drop(t.to), told!("Curve for {name} removed", name))?;
            }
            Key::Clear => {
                let all = self.carried().all;
                let who = all.iter().filter(|h| !h.carry.is_empty());
                let mut who: Vec<usize> = who.map(|h| h.index).collect();
                let along = self.carried_along(&[]).into_iter();
                who.extend(along.filter(|(_, c)| !c.is_empty()).map(|(i, _)| i));
                self.carried.chosen.clear();
                let none = Change::All(Carry::default());
                self.carried_give(&who, none, say("Event curves removed").into())?;
            }
            _ => {}
        }
        Ok(())
    }
    /// Show the curves and take the keys, or put them away.
    fn carried_open(&mut self) -> Result<()> {
        let away = self.carried_focused();
        if self.events_focused() && !self.events_shown() {
            // From the arrangement the way goes through the editor.
            self.events_open_editor()?;
        }
        self.events.focus = false;
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.carried.focus = !away;
        self.carried.help = false;
        if self.events_shown() {
            self.events.panel = if away { events::Side::Event } else { events::Side::Curves };
            self.stretch_leave();
        } else {
            self.carried.open = !away;
        }
        match away {
            true => self.status = say("Event curves hidden").into(),
            false => self.carried_tell(),
        }
        Ok(())
    }
    /// The page of curves in the editor of events was opened or left. The keys
    /// stay with the events until somebody asks for them.
    pub(super) fn carried_turned(&mut self) {
        self.carried.focus = false;
        if self.carried_events() {
            self.carried_tell();
        }
    }
    fn carried_escape(&mut self) -> Result<()> {
        let busy = self.carried.draft.take().is_some();
        self.carried.held = None;
        if self.carried_let_go() || busy {
            self.carried.chosen = std::mem::take(&mut self.carried.kept);
            self.status = say("Cancelled. Nothing changed").into();
        } else if std::mem::take(&mut self.carried.help) {
        } else if self.carried_unlearn() {
            self.status = say("No control is waited for").into();
        } else if !self.carried.chosen.is_empty() {
            self.carried.chosen.clear();
            self.status = say("No point chosen").into();
        } else {
            self.carried.focus = false;
            self.status = say("Keys go back to the notes and events   •   Click a curve for its keys").into();
        }
        Ok(())
    }
    /// Once per frame: a control that was waited for has been moved.
    pub(super) fn carried_tick(&mut self) -> Result<()> {
        if self.carried.finder.is_some() && !self.carried_shown() {
            self.carried.finder = None;
        }
        let Some(l) = &self.carried.learn else {
            return Ok(());
        };
        if l.track != self.carried_track() {
            self.carried_unlearn();
            return Ok(());
        }
        // It is done once the hand has let go.
        if self.drag.is_some() {
            return Ok(());
        }
        let Some((owner, to)) = self.arrange.strands.touched.clone() else {
            return Ok(());
        };
        let Some(l) = self.carried.learn.take() else {
            return Ok(());
        };
        // What it is about may be behind another page.
        let page = std::mem::replace(&mut self.tab, Tab::Notes);
        let slot = std::mem::replace(&mut self.events.slot, l.slot);
        self.roll_sync();
        self.events_tidy();
        if self.events_shown() {
            self.events.picks = l.picks;
            self.events_tidy();
        }
        let done = self.carried_new(owner, to);
        self.tab = page;
        if page != Tab::Notes {
            self.events.slot = slot;
        }
        done
    }
    /// Wait for no control any more. True if one was waited for.
    fn carried_unlearn(&mut self) -> bool {
        let Some(l) = self.carried.learn.take() else {
            return false;
        };
        let touched = &mut self.arrange.strands.touched;
        *touched = touched.take().or(l.before);
        true
    }
}
/// A line drawn by hand has more points than anybody needs.
fn thinned(before: &Trace, mut t: Trace) -> Trace {
    if t.points.len() > MAX_POINTS.min(before.points.len() + 8) {
        t.points = pointer::thin(&t.points, 0.004);
    }
    t.points.truncate(MAX_POINTS);
    t
}
/// A shift as a share of the setting's range.
pub fn amount_name(v: f32) -> String {
    match format!("{:+.1}", v * 100. + 0.).strip_suffix(".0") {
        Some(whole) => told!("{whole}%", whole = lang::own(whole)),
        None => told!("{what:+.1}%", what = v * 100. + 0.),
    }
}
/// A time of a curve on its clock.
pub fn time_name(t: &Trace, at: u64) -> String {
    match t.seconds {
        true => told!("{what:.0} ms", what = at as f64 * 1000. / RATE as f64),
        false => told!("beat {what:.2}", what = at as f64 / PPQ as f64 + 1.),
    }
}
pub fn length_name(t: &Trace) -> String {
    match t.seconds {
        true => told!("{what:.0} ms", what = t.len as f64 * 1000. / RATE as f64),
        false => {
            let text = format!("{:.2}", t.len as f64 / PPQ as f64);
            let text = text.trim_end_matches('0').trim_end_matches('.');
            let beats = lang::decimal(text.into());
            counted!(usize::from(text != "1") + 1, "{beats} beat", "{beats} beats", beats)
        }
    }
}
/// How many curves one of them can still take.
pub fn full(s: &Shown) -> bool {
    s.all.iter().all(|h| h.carry.traces().len() >= MAX_TRACES)
}
