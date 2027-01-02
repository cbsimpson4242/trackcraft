// SPDX-License-Identifier: GPL-3.0-or-later
//! The window in which a wavetable is made and changed, wherever it is played:
//! by an oscillator of an instrument, a module of a patch or a modulator. It
//! shows all cycles in a row, one of them as a wave to draw in, and its
//! harmonics as bars. Beside them is the list of tables that come with the
//! program or were saved. The table itself stays where it is played. The window
//! reads it from there each time, and every change goes back as one step of the
//! history.
use super::{
    curves::COLUMNS,
    midi::instrument::waves::{self, Goal, FORMULA},
    *,
};
use crate::{
    audio::{
        automation::Owner,
        instruments::{Kind as Sound, TABLED},
        modulation as model,
        wavetable::{
            formula::Formula,
            sheet::{self, Fill, BARS},
            supply, Own, MOST,
        },
    },
    session::{
        library::{Catalogue, Item, Origin, What},
        preset::{content::Content, Kind},
    },
    studio::patch::Home,
};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
};

/// What has the keys in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Face {
    #[default]
    Wave,
    /// The bars of the harmonics: how loud they are, and where they begin.
    Level,
    Phase,
    Tables,
}
impl Face {
    const ALL: [Self; 4] = [Self::Wave, Self::Level, Self::Phase, Self::Tables];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// To the wave, the bars and the list, one after the other.
    Face(i32),
    Across(i32, bool),
    Up(i32, bool),
    Edge(bool),
    Frame(i32),
    /// The other end of what is filled.
    Mark,
    Zero,
    /// A copy of the cycle behind it, and the cycle away.
    More,
    Less,
    Fill(Fill),
    Even,
    Centre,
    Start,
    Agree,
    New,
    Formula,
    /// The clip that is cut, and how many cycles that and an expression give.
    Clip(i32),
    Count(i32),
    Pitch,
    Spectra,
    /// Tables of another sort in the list.
    Category(i32),
    Use,
    Save,
    Listen,
    Close,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Outside the window, and the window where nothing else is.
    Back,
    Panel,
    /// All cycles in a row.
    Strip,
    Wave,
    Level,
    Phase,
    /// A table of the list, counted from the first in view.
    Row(u16),
    Do(Key),
}
/// What the pointer holds.
#[derive(Clone, Debug)]
struct Held {
    /// The state of the project that it began with.
    from: u64,
    face: Face,
    /// Where it was last: the place across, and the value there.
    last: (f64, f64),
    wave: Vec<f32>,
    /// Harmonics that it has passed, with their new level and phase.
    bars: Vec<(usize, f64, f64)>,
    changed: bool,
}
/// The window of one table.
pub struct Bench {
    pub(in crate::studio) goal: Goal,
    pub title: String,
    pub face: Face,
    /// The cycle on show, and the other end of what is filled.
    pub at: usize,
    pub mark: Option<usize>,
    /// The place in the wave and the harmonic that the keys move.
    pub spot: usize,
    pub bar: usize,
    /// The category on show, all for zero.
    pub sort: usize,
    pub pick: usize,
    pub top: Cell<usize>,
    /// Tables in view, as they were drawn last.
    pub shown: Cell<usize>,
    held: Option<Held>,
    /// The tables of the catalogue that they were taken from.
    list: RefCell<(usize, Arc<Vec<Arc<Item>>>)>,
}
/// Places of a wave that the keys go to.
pub const SPOTS: usize = 64;
/// Sorts of tables that the list can be narrowed to, before those of the
/// program.
const ANY: &str = "All wavetables";
const OWN: &str = "Yours";
/// The pointer draws a little past the edge as well.
const RIM: f32 = 6.;
/// Above it stands the name of the part.
const NAME: f32 = 18.;
const GONE: &str = "What played this wavetable is gone";
pub(in crate::studio) const NONE: &str =
    "Choose an oscillator, a module or a modulator that reads a wavetable on its page first";

fn plural(n: usize, one: &'static str) -> String {
    lang::count(n, one)
}
fn cycle(i: usize, d: i32, n: usize) -> usize {
    (i as i64 + d as i64).rem_euclid(n.max(1) as i64) as usize
}
/// Places of a canvas.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Frame {
    pub fn of(hit: Hit) -> Self {
        Self {
            x: hit.x + RIM,
            y: hit.y + NAME,
            w: hit.w - 2. * RIM,
            h: hit.h - NAME - RIM,
        }
    }
    /// From 0 to 1 across, and from 0 at the foot to 1.
    fn read(&self, x: f32, y: f32) -> (f64, f64) {
        let at = ((x - self.x) / self.w) as f64;
        let up = 1. - ((y - self.y) / self.h) as f64;
        (at.clamp(0., 1.), up.clamp(0., 1.))
    }
}
/// Small levels have to be seen as well, so bars stand as high as their root.
pub fn tall(level: f64) -> f64 {
    level.clamp(0., 1.).sqrt()
}
fn level_of(tall: f64) -> f64 {
    tall * tall
}

impl Bench {
    fn new(goal: Goal, title: String) -> Self {
        Self {
            goal,
            title,
            face: Face::Wave,
            at: 0,
            mark: None,
            spot: SPOTS / 4,
            bar: 1,
            sort: 0,
            pick: 0,
            top: Cell::new(0),
            shown: Cell::new(1),
            held: None,
            list: RefCell::default(),
        }
    }
    pub fn listing(&self) -> bool {
        self.face == Face::Tables
    }
    /// What is filled, its ends with it.
    pub fn range(&self) -> Option<(usize, usize)> {
        let to = self.mark.filter(|m| *m != self.at)?;
        Some((self.at.min(to), self.at.max(to)))
    }
    /// What the list can be narrowed to.
    pub fn sorts() -> Vec<&'static str> {
        let own = supply::CATEGORIES.iter().copied();
        [ANY, OWN].into_iter().chain(own).collect()
    }
    fn wants(&self, i: &Item) -> bool {
        let own = !matches!(i.origin, Origin::Factory(_));
        match self.sort {
            0 => true,
            1 => own,
            k => Self::sorts().get(k) == Some(&i.about.category.as_str()),
        }
    }
    fn gather(&self, all: &Arc<Catalogue>) -> Arc<Vec<Arc<Item>>> {
        let mark = Arc::as_ptr(all) as usize ^ (self.sort + 1).rotate_right(8);
        let mut list = self.list.borrow_mut();
        if list.0 != mark {
            let table = |i: &&Arc<Item>| i.what == What::Preset(Kind::Table) && self.wants(i);
            let mut out: Vec<Arc<Item>> = all.items.iter().filter(table).cloned().collect();
            out.sort_by_key(|i| match i.origin {
                Origin::Factory(_) => (true, String::new()),
                _ => (false, i.about.name.to_lowercase()),
            });
            *list = (mark, Arc::new(out));
        }
        list.1.clone()
    }
    /// Go to a table of the list.
    pub(in crate::studio) fn choose(&mut self, i: usize) {
        (self.pick, self.face) = (i, Face::Tables);
        self.follow();
    }
    /// Keep the chosen table in view.
    fn follow(&mut self) {
        let (row, shown) = (self.pick / COLUMNS, self.shown.get().max(1));
        let top = self.top.get().min(row).max((row + 1).saturating_sub(shown));
        self.top.set(top);
    }
}

// ------------------------------------------------------------- where it plays

/// What plays there, if it is there: its own table, or none while a built-in
/// one plays.
fn own_in(s: &Session, goal: Goal) -> Option<Option<&Own>> {
    match goal {
        Goal::Oscillator(track, way, osc) => {
            let lane = s.tracks.get(track)?.lane.within(way.path())?;
            let p = lane.sequence.as_ref()?.patch.as_ref()?;
            (p.kind.tables().len() > osc).then(|| p.waves[osc].as_ref())
        }
        Goal::Module(track, way, home, id) => {
            let lane = s.tracks.get(track)?.lane.within(way.path())?;
            if let Home::Notes(k) = home {
                // Not the one of the track, if the note effect is gone.
                lane.sequence.as_ref()?.fx.get(k)?.patch.as_ref()?;
            }
            let n = patch::shown_of(lane, home).node(id)?;
            n.kind.tabled().map(|_| n.waves.as_ref())
        }
        Goal::Modulator(owner, way, id) => {
            let m = model::all_in(s, owner, way)?.get(id)?;
            (m.kind == model::Kind::Scan).then_some(m.waves.as_ref())
        }
    }
}
/// Let it play another one.
pub(in crate::studio) fn own_set(s: &mut Session, goal: Goal, own: Option<Own>) -> Result<()> {
    match goal {
        Goal::Oscillator(track, ..) | Goal::Module(track, ..) => {
            heard(s, track, |s| own_put(s, goal, own))?;
        }
        Goal::Modulator(..) => own_put(s, goal, own)?,
    }
    // The same cycles from elsewhere are kept once.
    s.share_waves();
    Ok(())
}
fn own_put(s: &mut Session, goal: Goal, own: Option<Own>) -> Result<()> {
    match goal {
        Goal::Oscillator(track, way, osc) => {
            let lane = &mut s.tracks.get_mut(track).context(GONE)?.lane;
            let lane = lane.within_mut(way.path()).context(GONE)?;
            let seq = lane.sequence.as_mut().context(GONE)?;
            let p = seq.patch.as_mut().context(GONE)?;
            give(p, osc, own)?;
        }
        Goal::Module(track, way, home, id) => {
            let lane = &mut s.tracks.get_mut(track).context(GONE)?.lane;
            let lane = lane.within_mut(way.path()).context(GONE)?;
            match home {
                Home::Track => {
                    lane.modular.node_mut(id).context(GONE)?.waves = own;
                    lane.modular.check()?;
                }
                Home::Notes(k) => {
                    let fx = &mut lane.sequence.as_mut().context(GONE)?.fx;
                    let held = &mut fx.get_mut(k).context(GONE)?.patch;
                    let mut p = held.as_ref().context(GONE)?.patch().clone();
                    p.node_mut(id).context(GONE)?.waves = own;
                    *held = Some(session::notefx::Program::new(p)?);
                }
            }
        }
        Goal::Modulator(owner, way, id) => {
            let all = model::all_mut_in(s, owner, way).context(GONE)?;
            all.get_mut(id).context(GONE)?.waves = own;
        }
    }
    Ok(())
}
/// Change something that the notes of a track are played with. A plain
/// instrument is heard from what was rendered of it, which is made anew.
pub(in crate::studio) fn heard<T>(
    s: &mut Session,
    track: usize,
    change: impl FnOnce(&mut Session) -> Result<T>,
) -> Result<T> {
    let old = s.tracks.get(track).context(GONE)?.clone();
    let out = change(s)?;
    s.reprint(track, &old)?;
    Ok(out)
}
/// Give a table to an oscillator, which then reads tables.
pub(super) fn give(
    p: &mut crate::audio::instruments::Patch,
    osc: usize,
    own: Option<Own>,
) -> Result<()> {
    ensure!(
        p.kind.tables().len() > osc,
        "This instrument reads no tables"
    );
    if p.kind == Sound::Parts && own.is_some() {
        p.set("osc.type", TABLED);
        p.set("more.type", 0.);
    }
    p.waves[osc] = own;
    Ok(())
}

impl Studio {
    /// The window is open, whatever lies on it.
    pub fn milling(&self) -> bool {
        let goal = self.desk.bench.as_ref().map(|b| b.goal);
        goal.is_some_and(|g| own_in(&self.now.session, g).is_some())
    }
    /// What the window is about is still there.
    pub(in crate::studio) fn tables_there(&self, b: &Bench) -> bool {
        own_in(&self.now.session, b.goal).is_some()
    }
    /// The oscillator, module or modulator with the focus that reads a table.
    pub(in crate::studio) fn tables_here(&self) -> Option<Goal> {
        let track = self.now.track;
        self.now.session.tracks.get(track)?;
        let real = |g: &Goal| own_in(&self.now.session, *g).is_some();
        if self.tab == Tab::Tools(11) && !self.mixer_shown() {
            let id = self.patch.focus;
            let node = id.map(|id| Goal::Module(track, self.way(), self.patch_home(), id));
            if let Some(g) = node.filter(real) {
                return Some(g);
            }
        }
        let owner = self.sway_owner().filter(|_| self.sway_strip());
        if let Some((owner, m)) = owner.zip(self.sway_chosen()) {
            let g = Goal::Modulator(owner, self.sway_way(), m.id);
            if real(&g) {
                return Some(g);
            }
        }
        if self.tab == Tab::Tools(3) && !self.mixer_shown() {
            let s = self.inst()?;
            return Some(Goal::Oscillator(track, self.way(), s.osc)).filter(real);
        }
        None
    }
    /// The one in the window, or else the one with the focus.
    pub(in crate::studio) fn tables_goal(&self) -> Option<Goal> {
        let open = self.desk.bench.as_ref().map(|b| b.goal);
        open.or_else(|| self.tables_here())
    }
    pub(in crate::studio) fn tables_refusal(&self) -> Option<&'static str> {
        if self.capturing() {
            return Some(commands::TAKING);
        }
        if self.live.running {
            return Some(commands::LIVE);
        }
        self.tables_goal().is_none().then_some(NONE)
    }
    fn tables_title(&self, goal: Goal) -> String {
        self.tables_named(goal).0
    }
    /// The title, and what plays the table for the end of a sentence.
    fn tables_named(&self, goal: Goal) -> (String, String) {
        let s = &self.now.session;
        match goal {
            Goal::Oscillator(track, _, osc) => {
                let name = self.owner_name(Owner::Track(track));
                let osc = osc + 1;
                (
                    told!("Wavetable of oscillator {osc} on {name}", osc, name),
                    told!("oscillator {osc} on {name}", osc, name),
                )
            }
            Goal::Module(track, way, home, id) => {
                let lane = s.tracks.get(track);
                let lane = lane.and_then(|t| t.lane.within(way.path()));
                let n = lane.and_then(|l| patch::shown_of(l, home).node(id));
                let n = n.map_or(String::new(), |n| n.title().to_string());
                (told!("Wavetable of the module {n}", n), told!("the module {n}", n))
            }
            Goal::Modulator(owner, way, id) => {
                let m = model::all_in(s, owner, way).and_then(|all| all.get(id));
                let m = m.map_or(String::new(), |m| match m.name.as_str() {
                    "" => say(m.kind.name()).into(),
                    name => name.into(),
                });
                (told!("Wavetable of the modulator {m}", m), told!("the modulator {m}", m))
            }
        }
    }
    /// Open the window for the table with the focus.
    pub(in crate::studio) fn tables_open(&mut self) -> Result<()> {
        self.editable()?;
        let goal = self.tables_here().context(NONE)?;
        self.release()?;
        self.hover = None;
        // A list that waits for a word would lie below the window and keep the
        // keys.
        self.arrange.strands.finder = None;
        self.envelope.finder = None;
        // The list comes from the library.
        self.browser_start();
        let title = self.tables_title(goal);
        self.desk.board = None;
        self.desk.bench = Some(Bench::new(goal, title));
        self.tables_say();
        Ok(())
    }
    /// The same with the keys on the list.
    pub(in crate::studio) fn tables_choose(&mut self) -> Result<()> {
        self.tables_open()?;
        if let Some(b) = &mut self.desk.bench {
            b.face = Face::Tables;
        }
        self.tables_say();
        Ok(())
    }
    /// The table in the window, or none while a built-in one plays.
    pub fn tables_own(&self) -> Option<&Own> {
        let b = self.desk.bench.as_ref()?;
        own_in(&self.now.session, b.goal)?
    }
    /// The cycle on show, as far as the pointer has got with it.
    pub fn tables_wave(&self) -> Option<Vec<f32>> {
        let b = self.desk.bench.as_ref()?;
        if let Some(h) = b.held.as_ref().filter(|h| h.from == self.now.id) {
            if h.face == Face::Wave {
                return Some(h.wave.clone());
            }
        }
        let own = self.tables_own()?;
        (own.cycles() > 0).then(|| own.cycle(b.at.min(own.cycles() - 1)))
    }
    /// Level and phase of each harmonic that has a bar, from the first on.
    pub fn tables_bars(&self) -> Vec<(f64, f64)> {
        let (Some(b), Some(own)) = (self.desk.bench.as_ref(), self.tables_own()) else {
            return vec![];
        };
        if own.cycles() == 0 {
            return vec![];
        }
        let parts = own.parts(b.at.min(own.cycles() - 1));
        let most = bars_of(own);
        let mut out: Vec<_> = (1..=most).map(|h| sheet::polar(&parts, h)).collect();
        if let Some(h) = b.held.as_ref().filter(|h| h.from == self.now.id) {
            for (k, level, phase) in &h.bars {
                out[k - 1] = (*level, *phase);
            }
        }
        out
    }
    /// The tables that can be chosen in the window.
    pub fn tables_list(&self) -> Arc<Vec<Arc<Item>>> {
        let Some(b) = &self.desk.bench else {
            return Arc::default();
        };
        b.gather(&self.browser.catalogue())
    }
    /// The clip that would be cut, and how many cycles come of it.
    pub fn tables_source(&self) -> (String, usize) {
        let e = &self.midi.inst.waves;
        let clips = self.waves_clips();
        let clip = clips.get(e.clip % clips.len().max(1));
        let name = clip.map_or(say("No audio yet").into(), |c| c.2.clone());
        (name, e.cycles)
    }
    /// What the window is about may be gone or have fewer cycles, by an undo or
    /// by another window.
    pub(in crate::studio) fn tables_follow(&mut self) {
        let Some(b) = &self.desk.bench else { return };
        let Some(own) = own_in(&self.now.session, b.goal) else {
            self.desk.bench = None;
            return;
        };
        let (last, most) = own.map_or((0, 1), |o| (o.cycles().saturating_sub(1), bars_of(o)));
        if let Some(b) = &mut self.desk.bench {
            b.at = b.at.min(last);
            b.mark = b.mark.filter(|m| *m <= last);
            b.bar = b.bar.clamp(1, most);
        }
    }
    /// Let it be played where the window is about, as one step.
    fn tables_put(&mut self, goal: Goal, label: &str, own: Own) -> Result<()> {
        self.arrange_change(label, |s| own_set(s, goal, Some(own)))
    }
    /// The same after an edit. What plays a built-in table starts with a sine.
    fn tables_edit(&mut self, label: &str, f: impl FnOnce(Own) -> Result<Own>) -> Result<()> {
        let goal = self.desk.bench.as_ref().context(NONE)?.goal;
        let now = match own_in(&self.now.session, goal).context(GONE)? {
            Some(own) if own.cycles() > 0 => own.clone(),
            _ => Own::sine(say("Drawn"))?,
        };
        let next = f(now)?;
        self.tables_put(goal, label, next)
    }
    /// A table from the library, for the one in the window or with the focus.
    pub(in crate::studio) fn tables_take(&mut self, own: Own) -> Result<String> {
        let goal = self.tables_goal().context(NONE)?;
        self.tables_put(goal, "Wavetable from the library", own)?;
        self.tables_follow();
        Ok(self.tables_place(goal))
    }
    /// What plays it, for the end of a sentence.
    pub(in crate::studio) fn tables_place(&self, goal: Goal) -> String {
        self.tables_named(goal).1
    }
    /// Something is there that reads a table.
    pub(in crate::studio) fn tables_reads(&self, goal: Goal) -> bool {
        own_in(&self.now.session, goal).is_some()
    }
    /// Keep the table in the library.
    pub(in crate::studio) fn tables_save(&mut self) -> Result<()> {
        let goal = self.tables_goal().context(NONE)?;
        let own = own_in(&self.now.session, goal).flatten();
        let own = own.context("A built-in table plays here. Make or load one first")?;
        ensure!(own.cycles() > 0, waves::lost(own));
        let own = own.clone();
        let name = own.name.clone();
        self.table_save(Content::Table(own), name)
    }
    /// Hear it swept from the first cycle to the last.
    fn tables_listen(&mut self) -> Result<()> {
        let own = self.tables_own();
        let own = own.context("A built-in table plays here. Make or load one first")?;
        let (own, name) = (own.clone(), own.name.clone());
        self.hear_table(name, own)
    }
    /// An expression was typed.
    pub(in crate::studio) fn tables_typed(&mut self, text: &str) -> Result<()> {
        let goal = self.desk.bench.as_ref().context(NONE)?.goal;
        let count = self.midi.inst.waves.cycles;
        let own = Formula::read(text)?.table(say("Formula"), count)?;
        self.midi.inst.waves.formula = text.into();
        self.tables_put(goal, "Wavetable from an expression", own)?;
        self.tables_follow();
        self.tables_say();
        Ok(())
    }

    // --------------------------------------------------------------- input

    /// What has the keys, for the status line.
    pub fn tables_point(&self) -> Option<String> {
        let b = self.desk.bench.as_ref()?;
        let Some(own) = self.tables_own() else {
            return Some(say("A built-in table plays. Draw, or choose one of the list").into());
        };
        if own.cycles() == 0 {
            return Some(waves::lost(own));
        }
        let mut out = told!("Cycle {at} of {cycles}", at = b.at + 1, cycles = own.cycles());
        if let Some((a, z)) = b.range() {
            out += &told!("   •   {from} to {to} marked", from = a + 1, to = z + 1);
        }
        match b.face {
            Face::Wave => {
                let wave = self.tables_wave()?;
                let x = wave.get(b.spot * wave.len() / SPOTS)?;
                let at = b.spot as f64 / SPOTS as f64 * 100.;
                out += &told!("   •   at {at:.1}%, level {level:+.1}%", at, level = x * 100.);
            }
            Face::Level | Face::Phase => {
                let all = self.tables_bars();
                let (level, phase) = all.get(b.bar.checked_sub(1)?)?;
                out += &told!(
                    "   •   harmonic {bar}, level {level:.1}%, phase {phase:.0}°",
                    bar = b.bar,
                    level = level * 100.,
                    phase = phase * 360.
                );
            }
            Face::Tables => {}
        }
        Some(out)
    }
    fn tables_say(&mut self) {
        let Some(b) = &self.desk.bench else { return };
        if b.face == Face::Tables {
            let list = self.tables_list();
            self.status = match list.get(b.pick) {
                Some(i) => said!(
                    "{name}, {pick} of {list}   •   Enter uses it",
                    name = i.about.name,
                    pick = b.pick + 1,
                    list = list.len()
                ),
                None => say("No wavetable of this sort. Save one with S").into(),
            };
        } else if let Some(text) = self.tables_point() {
            self.status = text.into();
        }
    }
    pub(in crate::studio) fn tables_key(&mut self, k: Key) -> Result<()> {
        self.tables_follow();
        let list = self.tables_list();
        let (count, most) = self
            .tables_own()
            .map_or((1, BARS), |o| (o.cycles().max(1), bars_of(o)));
        let Some(b) = &mut self.desk.bench else {
            bail!("Open the wavetable window first");
        };
        b.held = None;
        let last = list.len().saturating_sub(1);
        match k {
            Key::Close => {
                self.desk.bench = None;
                self.status = say("Wavetable window closed").into();
                return Ok(());
            }
            Key::Face(d) => {
                let at = Face::ALL.iter().position(|f| *f == b.face).unwrap_or(0);
                b.face = Face::ALL[cycle(at, d, Face::ALL.len())];
            }
            Key::Category(d) => {
                b.sort = cycle(b.sort, d, Bench::sorts().len());
                (b.pick, b.face) = (0, Face::Tables);
                b.top.set(0);
            }
            Key::Frame(d) => {
                b.at = cycle(b.at, d, count);
            }
            Key::Mark => {
                b.mark = match b.mark {
                    Some(m) if m == b.at => None,
                    _ => Some(b.at),
                };
                self.status = match b.mark {
                    Some(m) => said!("Cycle {number} marked. Go to another one and fill", number = m + 1),
                    None => say("No cycle is marked").into(),
                };
                return Ok(());
            }
            // The list takes the keys that go somewhere.
            Key::Across(..) | Key::Up(..) | Key::Edge(_) if b.face == Face::Tables => {
                let to = |by: i32| (b.pick as i64 + by as i64).clamp(0, last as i64) as usize;
                b.pick = match k {
                    Key::Across(d, _) => to(d),
                    Key::Up(d, _) => to(-d * COLUMNS as i32),
                    Key::Edge(end) if end => last,
                    _ => 0,
                };
                b.follow();
            }
            Key::Use => {
                let item = list.get(b.pick).filter(|_| b.face == Face::Tables);
                let item = item.context("Choose a table of the list first")?.clone();
                return self.take_item(item, browser::Target::Table);
            }
            Key::Edge(end) => match b.face {
                Face::Wave => b.spot = if end { SPOTS - 1 } else { 0 },
                _ => b.bar = if end { most } else { 1 },
            },
            Key::Across(d, _) => match b.face {
                Face::Wave => b.spot = cycle(b.spot, d, SPOTS),
                _ => b.bar = cycle(b.bar - 1, d, most) + 1,
            },
            Key::Clip(d) => {
                let clips = self.waves_clips();
                ensure!(!clips.is_empty(), "This project has no audio yet");
                let e = &mut self.midi.inst.waves;
                e.clip = cycle(e.clip % clips.len(), d, clips.len());
                self.status = said!("{what} is cut", what = clips[e.clip].2);
                return Ok(());
            }
            Key::Count(d) => {
                let e = &mut self.midi.inst.waves;
                e.cycles = if d > 0 { e.cycles * 2 } else { e.cycles / 2 }.clamp(1, MOST);
                let many = plural(e.cycles, "cycle");
                self.status = said!("Expressions and clips give {many}", many);
                return Ok(());
            }
            Key::Save => return self.tables_save(),
            Key::Listen => return self.tables_listen(),
            Key::Formula => {
                let text = self.midi.inst.waves.formula.clone();
                self.enter(
                    entry::What::Formula,
                    "Wavetable from an expression",
                    text,
                    FORMULA,
                );
                return Ok(());
            }
            k => return self.tables_change(k),
        }
        self.tables_say();
        Ok(())
    }
    /// Keys that change the table.
    fn tables_change(&mut self, k: Key) -> Result<()> {
        let b = self.desk.bench.as_ref().context(NONE)?;
        let (goal, at, face, range) = (b.goal, b.at, b.face, b.range());
        match k {
            Key::Up(d, fine) => {
                let (spot, bar) = (b.spot, b.bar);
                let step = if fine { 0.01 } else { 0.05 } * f64::from(d);
                match face {
                    Face::Wave => self.tables_edit("Wave drawn", |own| {
                        let mut wave = own.cycle(at);
                        raise(&mut wave, spot, step as f32 * 2.);
                        own.redrawn(at, &wave)
                    })?,
                    _ => self.tables_edit("Harmonic", |own| {
                        let (level, phase) = sheet::polar(&own.parts(at), bar);
                        let (level, phase) = match face {
                            Face::Level => (level_of((tall(level) + step).clamp(0., 1.)), phase),
                            _ => (level, phase + step / 2.),
                        };
                        ensure!(face == Face::Level || level > 0., "This harmonic is silent");
                        own.barred(at, &[(bar, level, phase)])
                    })?,
                }
            }
            Key::Zero => {
                let (spot, bar) = (b.spot, b.bar);
                self.tables_edit("Back to zero", |own| match face {
                    Face::Level => own.barred(at, &[(bar, 0., 0.)]),
                    Face::Phase => {
                        let level = sheet::polar(&own.parts(at), bar).0;
                        own.barred(at, &[(bar, level, 0.)])
                    }
                    Face::Wave => {
                        let mut wave = own.cycle(at);
                        let now = wave[spot * wave.len() / SPOTS];
                        raise(&mut wave, spot, -now);
                        own.redrawn(at, &wave)
                    }
                    Face::Tables => bail!("Go to the wave or the bars first"),
                })?;
            }
            Key::More => {
                self.tables_edit("Cycle added", |own| own.doubled(at, 1))?;
                if let Some(b) = &mut self.desk.bench {
                    b.at += 1;
                    b.mark = b.mark.map(|m| m + usize::from(m > at));
                }
            }
            Key::Less => {
                self.tables_edit("Cycle removed", |own| own.without(at))?;
                if let Some(b) = &mut self.desk.bench {
                    b.mark = b.mark.filter(|m| *m != at);
                    b.mark = b.mark.map(|m| m - usize::from(m > at));
                }
            }
            Key::Fill(how) => {
                let (a, z) = range.context("Mark the cycle at the other end with M first")?;
                let label = match how {
                    Fill::Crossfade => "Cycles filled by cross-fade",
                    Fill::Spectrum => "Cycles filled by spectrum",
                };
                self.tables_edit(label, |own| own.filled(a, z, how))?;
            }
            Key::Even => self.tables_edit("Every cycle at full scale", |own| own.evened())?,
            Key::Centre => self.tables_edit("Constant part removed", |own| own.centred())?,
            Key::Start => self.tables_edit("Cycles begin alike", |own| own.started())?,
            Key::Agree => self.tables_edit("Phases agree", |own| own.agreed())?,
            Key::New => {
                let own = Own::sine(say("Drawn"))?;
                self.tables_put(goal, "New wavetable", own)?;
            }
            Key::Pitch | Key::Spectra => {
                let clips = self.waves_clips();
                let e = &self.midi.inst.waves;
                let (most, at) = (e.cycles, e.clip % clips.len().max(1));
                let (track, clip, _) = clips.get(at).context("This project has no audio yet")?;
                let (track, clip) = (*track, *clip);
                self.finish_write();
                let s = &self.now.session;
                let (own, said) = match k {
                    Key::Pitch => {
                        let (own, key) = s.clip_waves(track, clip, most)?;
                        (own, waves::cut_at(key))
                    }
                    _ => {
                        let own = s.clip_spectra(track, clip, most)?;
                        (own, say("Cut by spectrum").into())
                    }
                };
                self.tables_put(goal, "Wavetable from a clip", own)?;
                self.tables_follow();
                self.tables_say();
                self.status += &told!("   •   {said}", said);
                return Ok(());
            }
            _ => {}
        }
        self.tables_follow();
        self.tables_say();
        Ok(())
    }
    fn tables_frame(&self, part: Part) -> Option<Frame> {
        let part = Action::Tables(part);
        let hit = self.hits.iter().rev().find(|h| h.action == part)?;
        Some(Frame::of(*hit))
    }
    pub(in crate::studio) fn tables_press(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Back | Part::Panel => Ok(()),
            Part::Do(k) => self.tables_key(k),
            Part::Row(n) => {
                let Some(b) = &mut self.desk.bench else {
                    return Ok(());
                };
                (b.pick, b.face) = (b.top.get() * COLUMNS + n as usize, Face::Tables);
                self.tables_key(Key::Use)
            }
            Part::Strip => {
                self.tables_reach(x);
                self.tables_say();
                Ok(())
            }
            Part::Wave => self.tables_grab(Face::Wave, x, y),
            Part::Level => self.tables_grab(Face::Level, x, y),
            Part::Phase => self.tables_grab(Face::Phase, x, y),
        }
    }
    /// Show the cycle under the pointer. With Shift, what is between that one
    /// and the one before it is marked.
    fn tables_reach(&mut self, x: f32) {
        let mark = self.midi.roll.mods.shift;
        let part = Action::Tables(Part::Strip);
        let hit = self.hits.iter().rev().find(|h| h.action == part).copied();
        let count = self.tables_own().map_or(1, |o| o.cycles().max(1));
        let (Some(h), Some(b)) = (hit, &mut self.desk.bench) else {
            return;
        };
        let at = ((x - h.x) / h.w).clamp(0., 1.) * count as f32;
        let was = b.at;
        b.at = (at as usize).min(count - 1);
        if mark {
            b.mark = b.mark.or(Some(was));
        }
        if b.face == Face::Tables {
            b.face = Face::Wave;
        }
    }
    /// Give the keys to what lies under a place, without changing it.
    pub(in crate::studio) fn tables_near(&mut self, part: Part, x: f32, y: f32) {
        let face = match part {
            Part::Wave => Face::Wave,
            Part::Level => Face::Level,
            Part::Phase => Face::Phase,
            _ => return self.tables_reach(x),
        };
        let most = self.tables_own().map_or(BARS, bars_of);
        let Some(f) = self.tables_frame(part) else {
            return;
        };
        let at = f.read(x, y).0;
        if let Some(b) = &mut self.desk.bench {
            b.face = face;
            match face {
                Face::Wave => b.spot = ((at * SPOTS as f64) as usize).min(SPOTS - 1),
                _ => b.bar = bar_at(at, most),
            }
        }
    }
    fn tables_grab(&mut self, face: Face, x: f32, y: f32) -> Result<()> {
        self.editable()?;
        self.tables_follow();
        let part = match face {
            Face::Wave => Part::Wave,
            Face::Level => Part::Level,
            _ => Part::Phase,
        };
        let damaged = self.tables_own().is_some_and(|o| o.cycles() == 0);
        ensure!(!damaged, "{tables_point}", tables_point = self.tables_point().unwrap_or_default());
        self.tables_near(part, x, y);
        let Some(f) = self.tables_frame(part) else {
            return Ok(());
        };
        let wave = match self.tables_wave() {
            Some(w) => w,
            None => Own::sine("")?.cycle(0),
        };
        let from = self.now.id;
        if let Some(b) = &mut self.desk.bench {
            b.held = Some(Held {
                from,
                face,
                last: f.read(x, y),
                wave,
                bars: vec![],
                changed: false,
            });
        }
        self.tables_motion(x, y);
        Ok(())
    }
    pub(in crate::studio) fn tables_motion(&mut self, x: f32, y: f32) -> bool {
        let face = self.desk.bench.as_ref().and_then(|b| b.held.as_ref());
        let Some(face) = face.map(|h| h.face) else {
            return false;
        };
        let part = match face {
            Face::Wave => Part::Wave,
            Face::Level => Part::Level,
            _ => Part::Phase,
        };
        let bars = match self.tables_own() {
            Some(_) => self.tables_bars(),
            // A sine to begin with.
            None => (0..BARS).map(|h| (f64::from(h == 0), 0.)).collect(),
        };
        let Some(f) = self.tables_frame(part) else {
            return false;
        };
        let (at, up) = f.read(x, y);
        let Some(b) = &mut self.desk.bench else {
            return false;
        };
        let Some(h) = &mut b.held else { return false };
        let (from, was) = h.last;
        // A straight line from where the pointer was, as it skips places.
        let between = |x: f64| match (at - from).abs() < 1e-9 {
            true => up,
            false => was + (up - was) * ((x - from) / (at - from)).clamp(0., 1.),
        };
        if face == Face::Wave {
            let last = (h.wave.len() - 1) as f64;
            let (a, z) = ((from.min(at) * last).round(), (from.max(at) * last).round());
            for i in a as usize..=z as usize {
                let y = (between(i as f64 / last) * 2. - 1.) as f32;
                h.changed |= h.wave[i] != y;
                h.wave[i] = y;
            }
            b.spot = ((at * SPOTS as f64) as usize).min(SPOTS - 1);
        } else {
            let most = bars.len();
            let (a, z) = (bar_at(from, most), bar_at(at, most));
            for k in a.min(z)..=a.max(z) {
                let up = match k == z {
                    true => up,
                    false => between((k as f64 - 0.5) / most as f64),
                };
                let (level, phase) = bars[k - 1];
                let next = match face {
                    Face::Level => (k, level_of(up), phase),
                    // A harmonic that is silent has no phase to set.
                    _ if level <= 0. => continue,
                    // The middle is where a sine begins.
                    _ => (k, level, (up - 0.5).rem_euclid(1.)),
                };
                h.bars.retain(|b| b.0 != k);
                h.bars.push(next);
                h.changed = true;
            }
            b.bar = z;
        }
        b.held.as_mut().unwrap().last = (at, up);
        self.tables_say();
        true
    }
    pub(in crate::studio) fn tables_release(&mut self) -> Result<()> {
        let held = self.desk.bench.as_mut().and_then(|b| b.held.take());
        let Some(h) = held.filter(|h| h.changed) else {
            return Ok(());
        };
        ensure!(
            h.from == self.now.id,
            "The project was changed in another window. Draw it again"
        );
        let at = self.desk.bench.as_ref().map_or(0, |b| b.at);
        match h.face {
            Face::Wave => self.tables_edit("Wave drawn", |own| own.redrawn(at, &h.wave))?,
            Face::Level => self.tables_edit("Levels of harmonics", |o| o.barred(at, &h.bars))?,
            _ => self.tables_edit("Phases of harmonics", |own| own.barred(at, &h.bars))?,
        }
        self.tables_follow();
        self.tables_say();
        Ok(())
    }
    /// A right click takes a bar away, or turns a button the other way.
    pub(in crate::studio) fn tables_secondary(&mut self, part: Part, x: f32, y: f32) -> Result<()> {
        match part {
            Part::Level | Part::Phase => {
                self.tables_near(part, x, y);
                self.tables_key(Key::Zero)
            }
            Part::Strip => {
                self.tables_reach(x);
                self.tables_key(Key::Mark)
            }
            _ => Ok(()),
        }
    }
    /// The wheel moves the list, or goes to another cycle, and nothing below the
    /// window.
    pub(in crate::studio) fn tables_wheel(&mut self, x: f32, y: f32, up: f32) -> bool {
        let Some(Action::Tables(part)) = self.hit(x, y).map(|h| h.action) else {
            return false;
        };
        if matches!(part, Part::Strip | Part::Wave | Part::Level | Part::Phase) {
            let count = self.tables_own().map_or(1, |o| o.cycles().max(1));
            if let Some(b) = self.desk.bench.as_mut().filter(|b| b.held.is_none()) {
                let to = b.at as f32 - up.round();
                b.at = to.clamp(0., (count - 1) as f32) as usize;
            }
            self.tables_say();
            return true;
        }
        let rows = self.tables_list().len().div_ceil(COLUMNS);
        if let Some(b) = &self.desk.bench {
            let most = rows.saturating_sub(b.shown.get()) as f32;
            let to = (b.top.get() as f32 - up.round()).clamp(0., most);
            b.top.set(to as usize);
        }
        true
    }
    /// Why a key of the window cannot do its work.
    pub(in crate::studio) fn tables_block(&self, k: Key) -> Option<&'static str> {
        let Some(b) = self.desk.bench.as_ref().filter(|_| self.milling()) else {
            return Some("Open the wavetable window first");
        };
        let quiet = matches!(
            k,
            Key::Face(_)
                | Key::Across(..)
                | Key::Edge(_)
                | Key::Frame(_)
                | Key::Mark
                | Key::Count(_)
                | Key::Category(_)
                | Key::Close
        );
        if quiet {
            return None;
        }
        let own = self.tables_own();
        match k {
            Key::Up(..) if b.face == Face::Tables => None,
            Key::Use if b.face != Face::Tables => Some("Choose a table of the list first"),
            Key::Zero if b.face == Face::Tables => Some("Go to the wave or the bars first"),
            Key::Save | Key::Listen if own.is_none() => {
                Some("A built-in table plays here. Make or load one first")
            }
            Key::Save => self.no_library(),
            Key::Fill(_) if b.range().is_none() => {
                Some("Mark the cycle at the other end with M first")
            }
            Key::Less if own.is_none_or(|o| o.cycles() < 2) => {
                Some("A table has at least one cycle")
            }
            Key::More if own.is_some_and(|o| o.cycles() >= o.room()) => {
                Some("There is no room for another cycle")
            }
            Key::Clip(_) | Key::Pitch | Key::Spectra if self.waves_clips().is_empty() => {
                Some("This project has no audio yet")
            }
            _ => None,
        }
        .or_else(|| self.tables_refusal())
    }
}
/// Harmonics of its cycles that have a bar.
fn bars_of(own: &Own) -> usize {
    (own.size().div_ceil(2) - 1).clamp(1, BARS)
}
fn bar_at(at: f64, most: usize) -> usize {
    ((at * most as f64) as usize).min(most - 1) + 1
}
/// Raise a wave at one of the places that the keys go to, and what is around it
/// less and less up to the next ones.
fn raise(wave: &mut [f32], spot: usize, by: f32) {
    let n = wave.len() as f32;
    let (at, wide) = (
        (spot * wave.len() / SPOTS) as f32,
        (n / SPOTS as f32).max(1.),
    );
    for (i, x) in wave.iter_mut().enumerate() {
        let far = (i as f32 - at).abs();
        // A cycle goes on with itself.
        let far = far.min(n - far);
        *x = (*x + by * (1. - far / wide).max(0.)).clamp(-1., 1.);
    }
}

#[cfg(test)]
#[path = "tables_tests.rs"]
mod tests;
