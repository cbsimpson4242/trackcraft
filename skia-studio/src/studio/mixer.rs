// SPDX-License-Identifier: GPL-3.0-or-later
//! The mixer: one strip for every track, folder, bus and the master. The list
//! of strips follows the rows of the arrangement, so folders fold here too.
//! Tracks keep the actions they have always had, `Action::Volume` and so on,
//! and folders and buses get theirs here. Drawn by `workspace/mixer.rs`.
use super::{
    arrange::On,
    inspector::Field,
    nest::tree::{self, Item},
    *,
};
use crate::audio::{
    automation::{self as auto, Owner, Param},
    levels::Loud,
    routing::{self, Bus, Master, Output, Send, Side, MAX_SENDS},
};
use session::{folders::Row, rig::Way as Path, stemtypes::Type};
use std::collections::{HashMap, HashSet};
use strips::pictures;

/// What a strip is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Track(usize),
    /// By position, with the identifier of its bus or zero.
    Folder(usize, u16),
    Bus(u16),
    /// Everything of a stem type, by its place in the stems view.
    Stem(u16),
    /// A layer of a track's instrument by the way to it, and a pad of the drum
    /// machine at the end of a way. See `strips/unfold.rs`.
    Layer(usize, Path),
    Pad(usize, Path, u8),
}
/// Parts of the mixer. Strips count from the first one, seen or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Select(u16),
    Volume(u16),
    Pan(u16),
    Mute(u16),
    Solo(u16),
    Arm(u16),
    Cue(u16),
    /// Its side of the crossfader.
    Side(u16),
    /// Controls of the master, as in `Master::PARAMS`, and the curve.
    Desk(u8),
    Law,
    Output(u16),
    Group(u16),
    /// A send by its place, and the row that adds one.
    Send(u16, u16),
    AddSend(u16),
    /// An insert: its name opens it, its lamp switches it.
    Insert(u16, u16),
    Power(u16, u16),
    /// The row that says how many are out of sight, of the sends or else of the
    /// inserts, and the one that a click there goes to.
    More(u16, bool, u16),
    /// One of the eight remote controls, and how their page is turned.
    Knob(u16, u8),
    Page(u16, strips::knobs::Leaf),
    Fold(u16),
    /// The clip mark of a strip. The master is one past the last.
    Clip(u16),
    /// Loudness of the mix, which a click begins again.
    Loud,
    /// The audio device that is heard, or with true the one recorded from.
    Device(bool),
    Master,
    Bar,
    /// Turns the stems view on and off.
    Stems,
    /// Automation of a strip, and what the mixer shows. See `strips.rs`.
    Auto(u16, strips::Piece),
    View(strips::View),
}
/// Kinds of insert, in the order the signal takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Plugin,
    /// A note effect in front of the instrument, by position.
    Player(usize),
    /// The modular patch.
    Patch,
    /// A sound device, by its place among those outside of splits.
    Module(usize),
    Device(usize),
    /// A device inside of another one, or an instrument container.
    Nested(Path, Item),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Insert {
    pub slot: Slot,
    pub name: String,
    pub on: bool,
    /// Deactivated, which is more than switched off.
    pub off: bool,
    /// How many devices it is inside of.
    pub depth: u8,
    /// What a strip with pictures shows of it.
    pub pic: Option<pictures::Pic>,
    /// What it listens to, if that is not its own sound.
    pub key: String,
}
#[derive(Clone, Debug)]
pub struct Strip {
    pub lane: Lane,
    pub name: String,
    pub depth: u8,
    pub folded: Option<bool>,
    pub gain: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Heard whatever else is soloed.
    pub safe: bool,
    pub cue: bool,
    pub side: Option<Side>,
    /// Deactivated.
    pub off: bool,
    pub comment: String,
    pub output: String,
    pub group: String,
    /// Bus, name, level, and whether it is taken before the fader.
    pub sends: Vec<(u16, String, f32, bool)>,
    pub inserts: Vec<Insert>,
    /// What part of the music it is, and whether that is its own mark.
    pub stem: Option<(Type, bool)>,
}
impl Strip {
    /// It has a fader. A folder without a bus only holds its tracks together.
    pub fn sounds(&self) -> bool {
        !matches!(self.lane, Lane::Folder(_, 0) | Lane::Stem(stemview::REST))
    }
    fn bus(&self) -> Option<u16> {
        match self.lane {
            Lane::Folder(_, id) | Lane::Bus(id) => Some(id).filter(|id| *id != 0),
            _ => None,
        }
    }
}
/// What the meters of a strip show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
    /// Highest peak of the last moments, and until when it stands.
    pub hold: f32,
    pub(super) until: Option<Instant>,
    /// Went over full scale since the mark was last cleared.
    pub clip: bool,
    /// Processor time the strip takes, of the time a block lasts.
    pub load: f32,
    /// Of strips with a tall meter: loudness of the last seconds in LUFS, the
    /// highest true peak since the marks were cleared as linear gain, and the
    /// gain reduction of the first dynamics device in decibels above zero.
    pub short: Option<f32>,
    pub top: Option<f32>,
    pub cut: Option<f32>,
}
impl Level {
    pub(super) fn hear(&mut self, peak: f32, rms: f32, fall: f32, now: Instant) {
        self.peak = (self.peak * fall).max(peak);
        self.rms = if rms > 0. { rms } else { self.rms * fall };
        if peak >= self.hold {
            self.hold = peak;
            self.until = Some(now + std::time::Duration::from_millis(1500));
        } else if self.until.is_none_or(|t| now > t) {
            self.hold = (self.hold * fall).max(self.peak);
        }
        self.clip |= peak > 1.;
        (self.short, self.cut) = (None, None);
    }
    /// Forget what was too high.
    pub(super) fn clear(&mut self) {
        (self.clip, self.top) = (false, None);
    }
}
/// The part of a strip that keys work on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spot {
    #[default]
    Volume,
    Pan,
    Output,
    Group,
    Send(usize),
    Insert(usize),
    /// A remote control, and the page of them.
    Knob(usize),
    Page,
    /// Of the master.
    Desk(usize),
    Law,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Strip(i32),
    Edge(bool),
    Spot(i32),
    Turn(i32),
    Fine(i32),
    Mute,
    Solo,
    /// This strip alone, and one that solos do not silence.
    SoloOnly,
    SoloSafe,
    /// On the cue, and the side of the crossfader.
    Cue,
    Side(i32),
    /// Deactivate the strip, or the insert with the focus.
    RestStrip,
    Rest,
    Arm,
    Bypass,
    Open,
    Carry(i32),
    AddSend,
    RemoveSend,
    Tap,
    Fold,
    Reset,
    /// Clip marks, and the loudness of the mix.
    Clear,
}
#[derive(Default)]
pub struct Mixer {
    pub strips: Vec<Strip>,
    /// Strip with the focus. One past the last is the master.
    pub at: usize,
    pub spot: Spot,
    /// First strip in view, and how many there is room for.
    pub left: usize,
    pub shown: usize,
    /// The selected row when the strips were put together last.
    here: Option<Lane>,
    pub tracks: Vec<Level>,
    pub buses: Vec<(u16, Level)>,
    pub master: Level,
    pub loud: Loud,
    grab: Option<Grab>,
    pub stems: stemview::View,
    /// What this window looks at beside the strips.
    pub own: strips::Own,
    /// What the strips were put together for.
    pub(super) built: strips::Built,
    /// Levels of layers and pads that are on show somewhere.
    pub(super) inner: Vec<(Lane, Level)>,
    /// A strip that this window does not have, and what has the focus instead.
    lost: Option<(Lane, Lane)>,
    pub(super) knobs: super::strips::knobs::Knobs,
    pub(super) printed: super::strips::printed::Printed,
    /// Meters of layers and pads that controllers ask for, and when.
    pub(super) asked: Vec<(Lane, Instant)>,
    /// Devices that are drawn on strips, for all windows.
    pub pool: device::pool::Pool,
}
struct Grab {
    part: Part,
    from: (f32, f32),
    /// Pixels for the whole range.
    travel: f32,
    base: Revision,
    changed: bool,
    /// An insert on its way to another place, and where that is.
    over: Option<(u16, u16)>,
    /// When the engine may get another graph.
    next: Option<Instant>,
}
impl Mixer {
    pub fn level(&self, lane: Lane) -> Level {
        match lane {
            Lane::Track(i) => self.tracks.get(i).copied().unwrap_or_default(),
            Lane::Folder(_, id) | Lane::Bus(id) => {
                let b = self.buses.iter().find(|b| b.0 == id);
                b.map_or(Level::default(), |b| b.1)
            }
            Lane::Stem(k) => self.stems.level(k),
            Lane::Layer(..) | Lane::Pad(..) => {
                let own = self.inner.iter().find(|l| l.0 == lane);
                own.map_or(Level::default(), |l| l.1)
            }
        }
    }
    /// A pan or a send is held.
    pub fn turns(&self) -> bool {
        let g = self.grab.as_ref();
        g.is_some_and(|g| matches!(g.part, Part::Pan(_) | Part::Send(..) | Part::Desk(_)))
    }
    /// The insert that is dragged, and the place it would take.
    pub fn carried(&self) -> Option<(u16, u16, u16)> {
        let g = self.grab.as_ref()?;
        match (g.part, g.over) {
            (Part::Insert(n, k), Some((m, to))) if n == m => Some((n, k, to)),
            _ => None,
        }
    }
    /// The same on its way to another strip, with that one and the insert that
    /// it goes ahead of. One past the last is the end.
    pub fn borne(&self) -> Option<(u16, u16, u16, u16)> {
        let g = self.grab.as_ref()?;
        match (g.part, g.over) {
            (Part::Insert(n, k), Some((m, to))) if n != m => Some((n, k, m, to)),
            _ => None,
        }
    }
}
fn inserts_of(chain: &[Device], sound: &audio::sound::Patch) -> Vec<Insert> {
    let modules = sound.modules.iter().enumerate();
    let modules = modules.map(|(k, m)| Insert {
        slot: Slot::Module(k),
        name: m.title(),
        on: m.on && sound.enabled,
        off: m.off,
        depth: 0,
        pic: None,
        key: String::new(),
    });
    let chain = chain.iter().enumerate().map(|(k, d)| Insert {
        slot: Slot::Device(k),
        name: lang::choice(&d.fx),
        on: d.enabled,
        off: d.off,
        depth: 0,
        pic: None,
        key: String::new(),
    });
    modules.chain(chain).collect()
}
/// Put what is inside of containers behind them.
fn nested(all: &mut Vec<Insert>, sound: &audio::sound::Patch, rows: Vec<tree::Row>) {
    let mut at = None;
    let deep: Vec<usize> = rows.iter().map(|r| r.depth).collect();
    for (n, r) in rows.into_iter().enumerate() {
        // Places without a device would only take room here.
        let empty = deep.get(n + 1).is_none_or(|d| *d <= r.depth);
        if matches!(r.item, Item::Chain(..)) && empty {
            continue;
        }
        if r.depth == 0 {
            // The container of instruments goes where the instrument is, which
            // is ahead of the patch and the sound devices.
            at = match r.item {
                Item::Rig => {
                    let first = |i: &Insert| !matches!(i.slot, Slot::Player(_) | Slot::Plugin);
                    Some(all.iter().position(first).unwrap_or(all.len()))
                }
                Item::Module(id) => {
                    let k = sound.modules.iter().position(|m| m.id == id);
                    let own = |i: &Insert| Some(i.slot) == k.map(Slot::Module);
                    all.iter().position(own).map(|i| i + 1)
                }
                _ => None,
            };
            if r.item != Item::Rig {
                continue;
            }
        }
        let Some(i) = &mut at else { continue };
        let new = Insert {
            slot: Slot::Nested(r.way, r.item),
            name: r.name,
            on: r.on,
            off: r.off,
            depth: r.depth.min(255) as u8,
            pic: None,
            key: String::new(),
        };
        all.insert(*i, new);
        *i += 1;
    }
}

impl Studio {
    /// Put the list of strips together again.
    pub(super) fn mixer_refresh(&mut self) {
        self.unfold_sync();
        let s = &self.now.session;
        // Thousands of sends look for their buses here.
        let names = s.routing.buses.iter().map(|b| (b.id, &b.name));
        let names: HashMap<u16, &String> = names.collect();
        let sends = |list: &[Send]| -> Vec<(u16, String, f32, bool)> {
            let one = |x: &Send| {
                let name = *names.get(&x.bus)?;
                Some((x.bus, name.clone(), x.level, x.pre))
            };
            list.iter().filter_map(one).collect()
        };
        let bus = |b: &Bus, lane, depth, folded, name: &str| Strip {
            lane,
            name: name.into(),
            depth,
            folded,
            gain: b.gain as f64,
            pan: b.pan as f64,
            mute: b.mute,
            solo: b.solo,
            safe: b.safe,
            cue: b.cue,
            side: b.side,
            off: b.off,
            comment: b.comment.clone(),
            output: self.output_name(b.output),
            group: String::new(),
            sends: sends(&b.sends),
            inserts: {
                let mut inserts = inserts_of(&[], &b.effects);
                let rows = tree::sound_rows(&b.effects, &|_, _, usual| usual);
                nested(&mut inserts, &b.effects, rows);
                inserts
            },
            stem: None,
        };
        let mut strips: Vec<Strip> = vec![];
        for l in &self.arrange.rows {
            match l.row {
                Row::Track(i) => {
                    let l_ = &s.tracks[i].lane;
                    let mut inserts = inserts_of(&l_.chain, &l_.sound);
                    if !l_.modular.nodes.is_empty() {
                        inserts.insert(
                            0,
                            Insert {
                                slot: Slot::Patch,
                                name: say("Patch").into(),
                                on: l_.modular.enabled,
                                off: l_.rest.patch,
                                depth: 0,
                                pic: None,
                                key: String::new(),
                            },
                        );
                    }
                    if let Some(p) = &l_.plugin {
                        inserts.insert(
                            0,
                            Insert {
                                slot: Slot::Plugin,
                                name: p.name(),
                                on: !l_.bypass,
                                off: l_.rest.plugin,
                                depth: 0,
                                pic: None,
                                key: String::new(),
                            },
                        );
                    }
                    let players = l_.players.iter().enumerate().map(|(i, p)| Insert {
                        slot: Slot::Player(i),
                        name: p.plugin.name(),
                        on: p.on,
                        off: p.off,
                        depth: 0,
                        pic: None,
                        key: String::new(),
                    });
                    inserts.splice(0..0, players);
                    if l_.rig.is_some() || l_.sound.modules.iter().any(|m| m.contains()) {
                        nested(&mut inserts, &l_.sound, self.tree_of(i));
                    }
                    strips.push(Strip {
                        lane: Lane::Track(i),
                        name: l_.name.clone(),

                        depth: l.depth,
                        folded: self.fold_state(i),
                        gain: l_.volume,
                        pan: l_.pan,
                        mute: l_.mute,
                        solo: l_.solo,
                        safe: l_.routing.safe,
                        cue: l_.routing.cue,
                        side: l_.routing.side,
                        off: l_.rest.track,
                        comment: l_.comment.clone(),
                        output: self.output_name(l_.routing.output),
                        group: match (l_.bus, l_.duck) {
                            (true, _) => told!("Group {group}", group = l_.group + 1),
                            (_, true) => told!("Ducks {group}", group = l_.group + 1),
                            _ => String::new(),
                        },
                        sends: sends(&l_.routing.sends),
                        inserts,
                        stem: None,
                    });
                    self.strips_unfold(&mut strips, i, &sends);
                }
                Row::Folder(k) => {
                    let f = &s.folders[k];
                    let plain = Bus::default();
                    let own = s.routing.bus(f.bus);
                    let lane = Lane::Folder(k, own.map_or(0, |b| b.id));
                    let b = own.unwrap_or(&plain);
                    strips.push(bus(b, lane, l.depth, Some(f.folded), &f.name));
                }
            }
        }
        let folders: HashSet<u16> = s.folders.iter().map(|f| f.bus).collect();
        for b in &s.routing.buses {
            if !folders.contains(&b.id) {
                strips.push(bus(b, Lane::Bus(b.id), 0, None, &b.name));
            }
        }
        if s.typed() {
            let types = s.types();
            for x in &mut strips {
                let (now, own) = match x.lane {
                    Lane::Track(i) => (&types.tracks[i], s.tracks[i].lane.stem.is_some()),
                    Lane::Folder(k, _) => (&types.folders[k], s.folders[k].stem.is_some()),
                    Lane::Bus(id) => match s.routing.index(id) {
                        Some(k) => (&types.buses[k], s.routing.buses[k].stem.is_some()),
                        None => continue,
                    },
                    Lane::Stem(_) | Lane::Layer(..) | Lane::Pad(..) => continue,
                };
                x.stem = now.clone().map(|t| (t, own));
            }
        }
        self.strips_pictured(&mut strips);
        self.strips_heed(&mut strips);
        self.mixer_keep(&strips);
        self.stem_strips(&mut strips);
        let built = self.strips_built();
        let m = &mut self.mixer;
        m.built = built;
        m.strips = strips;
        // As many as were drawn last.
        let drawn = |h: &&Hit| matches!(h.action, Strip(Part::Select(_)));
        let n = self.hits.iter().filter(drawn).count();
        if n > 0 {
            m.shown = n;
        }
        m.at = m.at.min(m.strips.len());
        m.left = m.left.min(m.count().saturating_sub(m.shown.max(1)));
        self.stem_focus();
        // The selected track and the strip with the focus are one thing.
        let here = self.mixer_row();
        let m = &mut self.mixer;
        let moved = m.here.replace(here) != Some(here);
        let row = m.strips.get(m.at).map(|s| s.lane);
        let on_row = matches!(row, Some(Lane::Track(_) | Lane::Folder(..)));
        if (on_row || moved) && row != Some(here) {
            let n = m.strips.iter().position(|s| s.lane == here);
            if let Some(n) = n.filter(|n| m.place(*n).is_some()) {
                m.at = n;
                self.mixer_reveal();
            }
        }
    }
    /// The focus stays on the strip of a layer or a bus when others come or go
    /// before it. Where a window does not have it, what is around it stands in.
    fn mixer_keep(&mut self, next: &[Strip]) {
        let m = &mut self.mixer;
        let Some(old) = m.strips.get(m.at).map(|s| s.lane) else {
            if !m.strips.is_empty() && !m.stems.on && !self.layout.stems {
                m.at = next.len();
            }
            return;
        };
        let lost = m.lost.take().filter(|l| l.1 == old);
        let want = lost.map_or(old, |l| l.0);
        if !want.inner() && !matches!(want, Lane::Bus(_)) {
            return;
        }
        let there = next.iter().position(|s| s.lane == want);
        if let Some(n) = there.or_else(|| Self::unfold_around(next, want)) {
            m.at = n;
            if there.is_none() {
                m.lost = Some((want, next[n].lane));
            }
        }
    }
    /// The strip of the selected row.
    fn mixer_row(&self) -> Lane {
        match self.focus_row() {
            Row::Track(i) => Lane::Track(i),
            Row::Folder(k) => Lane::Folder(k, self.now.session.folders[k].bus),
        }
    }
    pub(super) fn mixer_reveal(&mut self) {
        let m = &mut self.mixer;
        let shown = m.shown.max(1);
        if let Some(at) = m.place(m.at).filter(|_| m.at < m.strips.len()) {
            m.left = m.left.min(at).max((at + 1).saturating_sub(shown));
        }
    }
    /// The mixer is on show, in the panel or in the whole window.
    pub(super) fn mixer_shown(&self) -> bool {
        self.layout.mixing() || self.tab == Tab::Mixer
    }
    pub(super) fn mixer_ready(&self) -> bool {
        self.mixer_shown() && !self.arrange.focus && !self.inspector.focus
    }
    /// Follow the meters. `fall` is what is left of a level since last time.
    pub(super) fn mixer_tick(&mut self, fall: f32) {
        let now = Instant::now();
        let s = &self.now.session;
        self.mixer.tracks.resize(s.tracks.len(), Level::default());
        let play = self.handplay.sounding(&self.play);
        for (i, l) in self.mixer.tracks.iter_mut().enumerate() {
            let rms = play.map_or(0., |p| p.levels().track(i));
            l.hear(self.peaks.get(i).copied().unwrap_or(0.), rms, fall, now);
            l.load = play.map_or(0., |p| p.load().track(i));
        }
        let old = std::mem::take(&mut self.mixer.buses);
        for (i, b) in s.routing.buses.iter().enumerate() {
            // Nearly always it is still in its place.
            let there = old.get(i).filter(|x| x.0 == b.id);
            let was = there.or_else(|| old.iter().find(|x| x.0 == b.id));
            let mut l = was.map_or(Level::default(), |x| x.1);
            let peak = play.map_or(0., |p| {
                let [a, b, _] = p.routing().bus(i);
                a.max(b)
            });
            let rms = play.map_or(0., |p| p.levels().bus(i));
            l.hear(peak, rms, fall, now);
            l.load = play.map_or(0., |p| p.load().bus(i));
            self.mixer.buses.push((b.id, l));
        }
        let rms = play.map_or(0., |p| p.levels().master());
        self.mixer.master.hear(self.master_peak, rms, fall, now);
        if let Some(p) = play {
            self.mixer.loud = p.levels().loud();
        }
        let loud = self.mixer.loud;
        self.mixer.master.short = play.map(|_| loud.short);
        self.mixer.master.top = Some(10f32.powf(loud.peak / 20.));
        self.strips_tick(fall);
        self.stem_tick(fall, now);
    }
    /// Something in the mixer still moves by itself.
    pub(super) fn mixer_active(&self) -> bool {
        let live = |l: &Level| l.hold > 0.001;
        (self.mixer_shown() || self.windows.others().any(|o| o.mixes()))
            && (self.mixer.pool.late
                || live(&self.mixer.master)
                || self.mixer.tracks.iter().any(live)
                || self.mixer.buses.iter().any(|b| live(&b.1))
                || self.mixer.inner.iter().any(|b| live(&b.1)))
    }

    // ------------------------------------------------------------- pointer

    /// The strip that was drawn at a place.
    pub(super) fn strip_under(&self, x: f32, y: f32) -> Option<usize> {
        self.hits.iter().find_map(|h| match h.action {
            Strip(Part::Select(n)) if x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h => {
                Some(n as usize)
            }
            _ => None,
        })
    }
    /// A control of a track was pressed on its strip, which gets the focus.
    pub(super) fn mixer_touch(&mut self, n: usize, a: Action) -> Result<()> {
        self.mixer_select(n)?;
        match a {
            Volume(_) => self.mixer.spot = Spot::Volume,
            Pan(_) => self.mixer.spot = Spot::Pan,
            _ => {}
        }
        Ok(())
    }
    fn strip(&self, n: u16) -> Result<&Strip> {
        self.mixer
            .strips
            .get(n as usize)
            .context("This strip is gone")
    }
    /// The track or bus of the strip with the focus. Folders without a bus
    /// have nothing that could be moved.
    pub(super) fn mixer_owner(&self) -> Option<Owner> {
        if self.mixer.strips.is_empty() {
            // Not put together yet.
            return Some(Owner::Track(self.now.track));
        }
        let Some(strip) = self.mixer.strips.get(self.mixer.at) else {
            return Some(Owner::PROJECT);
        };
        // The fader of a stem type belongs to the project.
        match strip.lane {
            Lane::Track(i) | Lane::Layer(i, _) | Lane::Pad(i, ..) => Some(Owner::Track(i)),
            Lane::Folder(_, 0) => None,
            Lane::Folder(_, id) | Lane::Bus(id) => Some(Owner::Bus(id)),
            Lane::Stem(_) => Some(Owner::PROJECT),
        }
    }
    /// The parameter that a part of the mixer sets.
    pub(super) fn mixer_param(&self, part: Part) -> Option<(Owner, Param)> {
        let owner = |n: u16| match self.mixer.strips.get(n as usize)?.lane {
            Lane::Track(i) | Lane::Layer(i, _) | Lane::Pad(i, ..) => Some(Owner::Track(i)),
            Lane::Folder(_, 0) | Lane::Stem(_) => None,
            Lane::Folder(_, id) | Lane::Bus(id) => Some(Owner::Bus(id)),
        };
        if let Part::Volume(n) = part {
            if let Lane::Stem(k) = self.mixer.strips.get(n as usize)?.lane {
                return self.stem_fader(k);
            }
        }
        let own = |n: u16, p| self.mixer.strips.get(n as usize)?.lane.setting(p);
        Some(match part {
            Part::Volume(n) => (owner(n)?, own(n, Param::Volume)?),
            Part::Pan(n) => (owner(n)?, own(n, Param::Balance)?),
            Part::Mute(n) => (owner(n)?, own(n, Param::Mute)?),
            Part::Knob(n, k) => {
                let lane = self.mixer.strips.get(n as usize)?.lane;
                return self.knob_param(lane, k.into());
            }
            Part::Desk(k) => (Owner::PROJECT, Master::PARAMS.get(k as usize)?.clone()),
            Part::Send(n, k) => {
                let bus = self.mixer.strips.get(n as usize)?.sends.get(k as usize)?.0;
                (owner(n)?, own(n, Param::Send(bus))?)
            }
            _ => return None,
        })
    }
    /// What A automates while the mixer has the keys.
    pub(super) fn mixer_focused(&self) -> Option<(Owner, Param)> {
        let n = self.mixer.at as u16;
        self.mixer_param(match self.mixer.spot {
            Spot::Volume => Part::Volume(n),
            Spot::Pan => Part::Pan(n),
            Spot::Send(k) => Part::Send(n, k as u16),
            Spot::Knob(k) => Part::Knob(n, k as u8),
            Spot::Desk(k) if self.mixer.at == self.mixer.strips.len() => Part::Desk(k as u8),
            _ => return None,
        })
    }
    pub(super) fn mixer_select(&mut self, n: usize) -> Result<()> {
        self.arrange.focus = false;
        self.inspector.focus = false;
        self.strips_keys_back();
        self.mixer.at = n.min(self.mixer.strips.len());
        match self.mixer.strips.get(n).map(|s| s.lane) {
            Some(Lane::Track(i)) => {
                self.arrange.folder = None;
                self.arrange.tracks.clear();
                if i != self.now.track {
                    self.action(Select(i))?;
                }
                self.arrange.on = On::Tracks;
            }
            Some(Lane::Folder(k, _)) => self.pick_folder(self.now.session.folders[k].id),
            Some(lane @ (Lane::Layer(i, _) | Lane::Pad(i, ..))) => {
                self.arrange.folder = None;
                self.arrange.tracks.clear();
                if i != self.now.track {
                    self.action(Select(i))?;
                }
                self.arrange.on = On::Tracks;
                self.unfold_choose(lane);
                (self.mixer.at, self.mixer.lost) = (n, None);
                self.mixer.here = Some(self.mixer_row());
            }
            _ => {
                self.arrange.folder = None;
                // A bus has no row. The one that is selected now has not been
                // chosen by anybody, so it does not take the focus.
                self.mixer.here = Some(self.mixer_row());
            }
        }
        self.mixer_reveal();
        Ok(())
    }
    pub(super) fn mixer_press(&mut self, part: Part, hit: Hit, x: f32, y: f32) -> Result<()> {
        if !matches!(part, Part::View(_)) {
            self.mixer.own.menu = false;
        }
        let twice = self.wave.twice();
        let n = match part {
            Part::Select(n)
            | Part::Volume(n)
            | Part::Pan(n)
            | Part::Mute(n)
            | Part::Solo(n)
            | Part::Arm(n)
            | Part::Cue(n)
            | Part::Side(n)
            | Part::Output(n)
            | Part::Group(n)
            | Part::Send(n, _)
            | Part::Knob(n, _)
            | Part::Page(n, _)
            | Part::AddSend(n)
            | Part::Insert(n, _)
            | Part::Power(n, _)
            | Part::More(n, ..)
            | Part::Fold(n) => Some(n),
            _ => None,
        };
        if let Some(n) = n {
            self.strip(n)?;
            self.mixer_select(n as usize)?;
        }
        if let Part::Desk(_) | Part::Law = part {
            self.mixer_select(self.mixer.strips.len())?;
        }
        let spot = match part {
            Part::Volume(_) => Some(Spot::Volume),
            Part::Pan(_) => Some(Spot::Pan),
            Part::Output(_) => Some(Spot::Output),
            Part::Group(_) => Some(Spot::Group),
            Part::Send(_, k) | Part::More(_, true, k) => Some(Spot::Send(k as usize)),
            Part::Insert(_, k) | Part::Power(_, k) | Part::More(_, _, k) => {
                Some(Spot::Insert(k as usize))
            }
            Part::Knob(_, k) => Some(Spot::Knob(k.into())),
            Part::Desk(k) => Some(Spot::Desk(k as usize)),
            Part::Law => Some(Spot::Law),
            _ => None,
        };
        let shift = self.midi.roll.mods.shift;
        self.mixer.spot = spot.unwrap_or(self.mixer.spot);
        match part {
            Part::Select(n) if twice => return self.mixer_name(n as usize),
            Part::Select(_) => {}
            Part::More(..) => self.mixer_say(),
            Part::Volume(_) | Part::Pan(_) | Part::Send(..) | Part::Desk(_) if twice => {
                return self.mixer_reset()
            }
            Part::Volume(_)
            | Part::Pan(_)
            | Part::Send(..)
            | Part::Knob(..)
            | Part::Desk(_)
            | Part::Bar
            | Part::Insert(..) => {
                if part != Part::Bar && !self.writes_beside_takes(Strip(part)) {
                    ensure!(!self.capturing(), commands::TAKING);
                }
                self.mixer.grab = Some(Grab {
                    part,
                    from: (x, y),
                    travel: match part {
                        Part::Volume(_) => (hit.h - 24.).max(60.),
                        Part::Pan(_) | Part::Send(..) | Part::Knob(..) | Part::Desk(_) => {
                            hit.w.max(20.)
                        }
                        _ => hit.w.max(1.),
                    },
                    base: self.now.clone(),
                    changed: false,
                    over: None,
                    next: None,
                });
                if part == Part::Bar {
                    self.mixer_motion(x, y);
                }
            }
            Part::Mute(_) if shift => return self.mixer_do(Key::RestStrip),
            Part::Mute(_) => return self.mixer_do(Key::Mute),
            Part::Cue(_) => return self.mixer_do(Key::Cue),
            Part::Side(_) => return self.mixer_do(Key::Side(1)),
            Part::Law => return self.mixer_do(Key::Turn(1)),
            Part::Solo(_) if self.midi.roll.mods.shift => return self.mixer_do(Key::SoloOnly),
            Part::Solo(_) => return self.mixer_do(Key::Solo),
            Part::Arm(_) => return self.mixer_do(Key::Arm),
            Part::Output(_) | Part::Group(_) => return self.mixer_do(Key::Turn(1)),
            Part::AddSend(_) => return self.mixer_do(Key::AddSend),
            Part::Power(..) if shift => return self.mixer_do(Key::Rest),
            Part::Power(..) => return self.mixer_do(Key::Bypass),
            Part::Fold(_) => return self.mixer_do(Key::Fold),
            Part::Clip(_) => self.clear_marks(true, false),
            Part::Loud => self.clear_marks(false, true),
            Part::Device(input) => return self.device_step(input, 1),
            Part::Master => self.mixer.at = self.mixer.strips.len(),
            Part::Stems => return self.stems_view(),
            Part::Auto(n, p) => return self.strip_piece(n.into(), p, 1),
            Part::Page(_, leaf) => return self.knobs_leaf(leaf, 1, twice),
            Part::View(strips::View::Edge) => {
                self.mixer.grab = Some(Grab {
                    part,
                    from: (x, y),
                    travel: f32::from(self.layout.strips.lanes),
                    base: self.now.clone(),
                    changed: false,
                    over: None,
                    next: None,
                })
            }
            Part::View(p) => return self.strips_view(p, 1),
        }
        Ok(())
    }
    /// Forget which strips went over full scale, and begin the loudness again.
    fn clear_marks(&mut self, clips: bool, loud: bool) {
        let m = &mut self.mixer;
        if clips {
            m.tracks.iter_mut().for_each(Level::clear);
            m.buses.iter_mut().for_each(|l| l.1.clear());
            m.inner.iter_mut().for_each(|l| l.1.clear());
            m.master.clear();
            if let Some(p) = self.handplay.sounding(&self.play) {
                p.levels().ears.again();
            }
            self.status = say("Clip marks cleared").into();
        }
        if loud {
            m.loud = Loud::default();
            if let Some(p) = self.handplay.sounding(&self.play) {
                p.levels().restart();
            }
            self.status = say("Loudness starts again").into();
        }
    }
    pub(super) fn mixer_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(g) = &mut self.mixer.grab else {
            return false;
        };
        let (dx, dy) = (x - g.from.0, g.from.1 - y);
        if g.part == Part::Bar {
            let bar = Action::Strip(Part::Bar);
            if let Some(h) = self.hits.iter().find(|h| h.action == bar) {
                let m = &mut self.mixer;
                let all = m.count().max(1) as f32;
                let mid = (x - h.x) / h.w.max(1.) * all - m.shown as f32 / 2.;
                let last = m.count().saturating_sub(m.shown.max(1));
                m.left = (mid.round().max(0.) as usize).min(last);
            }
            return true;
        }
        if g.part == Part::View(strips::View::Edge) {
            // What is drawn is all there is room for.
            let to = (g.travel + dy).max(0.) as u16;
            let _ = self.row_height(|_| to);
            return true;
        }
        if !g.changed && dx.abs().max(dy.abs()) < 2. {
            return true;
        }
        if let Part::Insert(n, k) = g.part {
            // Over another insert of the same kind it would take that place.
            let over = self.hits.iter().find_map(|h| match h.action {
                Action::Strip(Part::Insert(m, to))
                    if m == n && y >= h.y && y < h.y + h.h && to != k =>
                {
                    Some((n, to))
                }
                _ => None,
            });
            let over = match self.strip_below(x).filter(|m| *m != n) {
                Some(m) => self.insert_goal((n, k), m, (x, y)),
                None => over,
            };
            if let Some(g) = &mut self.mixer.grab {
                g.over = over;
            }
            return true;
        }
        g.changed = true;
        let (part, travel, base) = (g.part, g.travel, g.base.session.clone());
        let fine = if self.midi.roll.mods.shift { 0.1 } else { 1. };
        let Some((owner, param)) = self.mixer_param(part) else {
            return true;
        };
        let Some(old) = auto::read(&base, owner, &param) else {
            return true;
        };
        let lane = self.strip_lane(part);
        let by = match part {
            Part::Volume(_) => dy / travel,
            // Sends and pans are drawn as short bars from left to right.
            _ => dx / travel + dy / 200.,
        };
        let v = match (part, lane) {
            // The gain of a pad is kept in decibels.
            (Part::Volume(_), Some(l @ Lane::Pad(..))) => {
                let at = (l.gain(old) / l.most()) as f32;
                l.ungain(f64::from((at + by * fine).clamp(0., 1.)) * l.most())
            }
            _ => (old + by * fine).clamp(0., 1.),
        };
        if let Part::Knob(..) = part {
            // Its page may be about anything, so it goes the way of all knobs.
            if let Err(e) = self.knob_drag(owner, param, v) {
                self.status = said!("{e:#}", e);
            }
            if self.play.is_some() && !self.live.running {
                let now = Instant::now();
                let wait = std::time::Duration::from_millis(60);
                let due = self.mixer.grab.as_mut().map(|g| match g.next {
                    Some(t) if t > now => t,
                    _ => *g.next.insert(now + wait),
                });
                self.param_rest(due);
            }
            return true;
        }
        let _ = auto::write(&mut self.now.session, owner, &param, v);
        strips::unfold::neat(&mut self.now.session, owner, &param);
        self.strand_touch(owner, &param);
        let level = matches!(param, Param::Volume | Param::Balance);
        if level && matches!(owner, Owner::Track(_)) || owner == Owner::PROJECT {
            self.update_mix();
            self.status = match part {
                Part::Desk(_) => self.desk_says(&param).into(),
                _ if matches!(param, Param::Trim(_)) => self.desk_says(&param).into(),
                _ => std::mem::take(&mut self.status),
            };
            return true;
        }
        if lane.is_some_and(Lane::inner) {
            // As the pages of layers and pads have it.
            if !param.played() {
                let _ = self.param_live(owner, &param);
            }
            if !matches!(param.inmost(), Param::Send(_)) {
                return true;
            }
        }
        // Buses and sends are part of the graph. A new one follows the hand as
        // often as it can be made without falling behind.
        let g = self.mixer.grab.as_mut().unwrap();
        let now = Instant::now();
        if self.play.is_some() && !self.live.running && g.next.is_none_or(|t| now >= t) {
            let done = self.rebuild();
            let took = now.elapsed();
            if let Some(g) = &mut self.mixer.grab {
                g.next = Some(now + took * 6 + std::time::Duration::from_millis(60));
            }
            if done.is_err() {
                return true;
            }
        }
        true
    }
    pub(super) fn mixer_release(&mut self) -> Result<bool> {
        let Some(g) = self.mixer.grab.take() else {
            return Ok(false);
        };
        if let (Part::Insert(n, k), Some(to)) = (g.part, g.over) {
            let (m, to) = to;
            match m == n {
                true => self.mixer_carry(n as usize, k as usize, to as usize)?,
                false => self.insert_across((n, k), (m, to))?,
            }
            return Ok(true);
        }
        if let (Part::Insert(..), false) = (g.part, g.changed) {
            self.mixer_do(Key::Open)?;
            return Ok(true);
        }
        if let (Part::Knob(..), true) = (g.part, g.changed) {
            self.midi_settings()?;
            self.param_rest(None);
            return Ok(true);
        }
        if g.changed {
            let lane = self.strip_lane(g.part);
            let tracks = matches!(lane, Some(Lane::Track(_) | Lane::Stem(_)));
            let fader = matches!(g.part, Part::Volume(_) | Part::Pan(_));
            let own = self.mixer_param(g.part).filter(|p| p.1.played());
            if let Some((owner, param)) = own {
                // A pad may have to be rendered with it.
                let v = auto::read(&self.now.session, owner, &param);
                self.now.session = g.base.session.clone();
                self.part_put(owner, param, v.context("This strip is gone")?)?;
                return Ok(true);
            }
            self.commit(g.base);
            if tracks && fader || matches!(g.part, Part::Desk(_)) {
                self.update_mix();
            } else {
                self.rebuild()?;
            }
        }
        Ok(true)
    }
    fn strip_lane(&self, part: Part) -> Option<Lane> {
        let n = match part {
            Part::Volume(n) | Part::Pan(n) | Part::Send(n, _) => n,
            _ => return None,
        };
        self.mixer.strips.get(n as usize).map(|s| s.lane)
    }
    /// The right button lowers, or goes back one.
    pub(super) fn mixer_secondary(&mut self, part: Part) -> Result<()> {
        let n = match part {
            Part::Output(n) | Part::Group(n) | Part::Send(n, _) | Part::Insert(n, _) => n,
            Part::Page(n, _) | Part::Knob(n, _) => n,
            Part::Volume(n) | Part::Pan(n) | Part::Solo(n) | Part::Side(n) => n,
            Part::Cue(_) => return self.cues_clear(),
            Part::Desk(_) | Part::Law => {
                self.mixer_select(self.mixer.strips.len())?;
                if let Part::Desk(k) = part {
                    self.mixer.spot = Spot::Desk(k as usize);
                    return self.mixer_reset();
                }
                return self.law_step(-1);
            }
            Part::Device(input) => return self.device_step(input, -1),
            Part::Auto(n, p) => return self.strip_piece(n.into(), p, -1),
            Part::View(p) => return self.strips_view(p, -1),
            _ => return Ok(()),
        };
        self.strip(n)?;
        self.mixer_select(n as usize)?;
        match part {
            Part::Solo(_) => return self.mixer_do(Key::SoloSafe),
            Part::Side(_) => return self.mixer_do(Key::Side(-1)),
            Part::Page(_, leaf) => return self.knobs_leaf(leaf, -1, false),
            Part::Output(_) => self.mixer.spot = Spot::Output,
            Part::Group(_) => self.mixer.spot = Spot::Group,
            Part::Knob(_, k) => {
                self.mixer.spot = Spot::Knob(k.into());
                return self.mixer_reset();
            }
            Part::Send(_, k) => {
                // A send has a level to drag and a tap to change.
                self.mixer.spot = Spot::Send(k as usize);
                return self.mixer_do(Key::Tap);
            }
            Part::Insert(_, k) => {
                self.mixer.spot = Spot::Insert(k as usize);
                return self.mixer_do(Key::Bypass);
            }
            Part::Volume(_) => {
                self.mixer.spot = Spot::Volume;
                return self.mixer_reset();
            }
            _ => {
                self.mixer.spot = Spot::Pan;
                return self.mixer_reset();
            }
        }
        self.mixer_do(Key::Turn(-1))
    }
    pub(super) fn mixer_wheel(&mut self, across: f32, up: f32) {
        let m = &mut self.mixer;
        let last = m.count().saturating_sub(m.shown.max(1)) as i64;
        let by = across - up;
        m.left = (m.left as i64 + by.round() as i64).clamp(0, last) as usize;
    }

    // ---------------------------------------------------------------- keys

    fn spots(&self) -> Vec<Spot> {
        let mut all = vec![Spot::Volume];
        if let Some(s) = self.mixer.strips.get(self.mixer.at) {
            if s.sounds() && !matches!(s.lane, Lane::Stem(_)) {
                all.push(Spot::Pan);
                if !s.lane.inner() {
                    all.push(Spot::Output);
                }
                if !s.group.is_empty() {
                    all.push(Spot::Group);
                }
                all.extend((0..s.sends.len()).map(Spot::Send));
                all.extend((0..s.inserts.len()).map(Spot::Insert));
                all.extend(self.knob_spots(s));
            }
        } else {
            all.extend([Spot::Desk(0), Spot::Law, Spot::Desk(1), Spot::Desk(2)]);
        }
        all
    }
    pub(super) fn mixer_say(&mut self) {
        self.mixer_refresh();
        if self.mixer.spot == Spot::Page && self.mixer.strips.get(self.mixer.at).is_some() {
            return self.knobs_say();
        }
        let m = &self.mixer;
        let Some(s) = m.strips.get(m.at) else {
            if let Spot::Desk(k) = m.spot {
                self.status = self.desk_says(&Master::PARAMS[k]).into();
                return;
            }
            if m.spot == Spot::Law {
                let law = self.now.session.routing.master.law.name();
                self.status = said!("Crossfader curve • {law}", law);
                return;
            }
            let db = 20. * self.now.session.master.max(1e-5).log10();
            self.status = said!("Master • {db:.1} dB   Up and Down change it", db);
            return;
        };
        let db = |g: f64| match g < 1e-4 {
            true => say("-inf dB").to_string(),
            false => told!("{what:.1} dB", what = 20. * g.log10() + 0.),
        };
        let what = match m.spot {
            _ if matches!(s.lane, Lane::Stem(stemview::REST)) => String::new(),
            Spot::Volume if matches!(s.lane, Lane::Stem(_)) => {
                told!("Trim {what}", what = stemview::told(s.gain as f32))
            }
            Spot::Volume => told!("Volume {db}", db = db(s.gain)),
            Spot::Pan => told!("Pan {pan:.0}", pan = s.pan * 100.),
            Spot::Output => told!("Output {output}", output = s.output),
            Spot::Group => match s.group.as_str() {
                "" => say("No group").into(),
                g => g.to_string(),
            },
            Spot::Send(k) => s.sends.get(k).map_or(say("No send").into(), |x| {
                let tap = if x.3 { "before" } else { "after" };
                told!("Send to {what} {db}, {tap} the fader", what = x.1, db = db(x.2 as f64), tap)
            }),
            Spot::Insert(k) => s.inserts.get(k).map_or(say("No insert").into(), |x| {
                let on = match (x.off, x.on) {
                    (true, _) => "deactivated",
                    (_, true) => "on",
                    _ => "off",
                };
                let key = match x.key.as_str() {
                    "" => String::new(),
                    key => told!(", listens to {key}", key = known(key)),
                };
                told!("{name} {on}{key}", name = x.name, on, key)
            }),
            Spot::Knob(k) => match self.strip_knob(s.lane, k) {
                Some(x) => told!("{name} {text}", name = x.name, text = x.text),
                None => say("Nothing on this knob").into(),
            },
            Spot::Page | Spot::Desk(_) | Spot::Law => String::new(),
        };
        self.status = said!("{name} • {what}", name = s.name, what);
    }
    /// Whether a key turns what writes its curve while takes are recorded.
    fn mixer_writes(&self, k: Key) -> bool {
        let turns = matches!(k, Key::Turn(_) | Key::Fine(_));
        let on = self.mixer_focused();
        turns && on.is_some_and(|(owner, p)| self.param_beside_takes(owner, &p))
    }
    pub fn mixer_do(&mut self, k: Key) -> Result<()> {
        let n = self.mixer.at;
        let strip = self.mixer.strips.get(n).cloned();
        let views = matches!(
            k,
            Key::Strip(_) | Key::Edge(_) | Key::Spot(_) | Key::Open | Key::Fold | Key::Clear
        );
        if !views {
            ensure!(!self.capturing() || self.mixer_writes(k), commands::TAKING);
            let level = matches!(
                k,
                Key::Turn(_)
                    | Key::Fine(_)
                    | Key::Mute
                    | Key::Solo
                    | Key::SoloOnly
                    | Key::Cue
                    | Key::Side(_)
            );
            let level = level || self.desk_ahead(k) || matches!(k, Key::Rest | Key::RestStrip);
            ensure!(!self.live.running || level, commands::LIVE);
        }
        if self.stem_strip_do(k)? || self.unfold_do(k)? {
            return Ok(());
        }
        match k {
            Key::Strip(d) => {
                let (m, last) = (&self.mixer, self.mixer.count() as i64);
                let at = m.place(n).unwrap_or(0) as i64;
                let to = m.strip_at((at + d as i64).clamp(0, last) as usize);
                self.mixer_select(to)?;
                if !self.spots().contains(&self.mixer.spot) {
                    self.mixer.spot = Spot::Volume;
                }
            }
            Key::Edge(end) => {
                let to = if end { self.mixer.count() } else { 0 };
                let to = self.mixer.strip_at(to);
                self.mixer_select(to)?;
            }
            Key::Spot(d) => {
                let all = self.spots();
                let at = all.iter().position(|s| *s == self.mixer.spot).unwrap_or(0);
                let next = (at as i32 + d).rem_euclid(all.len() as i32);
                self.mixer.spot = all[next as usize];
            }
            Key::Turn(d) | Key::Fine(d) => {
                let fine = matches!(k, Key::Fine(_));
                self.mixer_turn(d, fine)?;
            }
            Key::SoloOnly | Key::SoloSafe => {
                let s = strip.context("The master has no mute or solo")?;
                let tracks = match s.lane {
                    Lane::Track(i) => vec![i],
                    // It has no bus, so this is about what is in it.
                    Lane::Folder(f, 0) => {
                        let s = &self.now.session;
                        let id = s.folders.get(f).context("This folder is gone")?.id;
                        s.folder_tracks(id).collect()
                    }
                    _ => vec![],
                };
                let bus = s.bus();
                ensure!(bus.is_some() || !tracks.is_empty(), "This folder is empty");
                return match k {
                    Key::SoloOnly => self.solo_these(&tracks, bus),
                    _ => self.safe_these(&tracks, bus),
                };
            }
            Key::Cue | Key::Side(_) | Key::RestStrip => {
                strip.context("Select a strip first")?;
                return match k {
                    Key::Cue => self.cue_here(),
                    Key::Side(d) => self.side_here(d),
                    _ => self.strips_turn_here(),
                };
            }
            Key::Rest => {
                let Spot::Insert(at) = self.mixer.spot else {
                    bail!("Select an insert first");
                };
                let s = strip.context("Select an insert first")?;
                let slot = s.inserts.get(at).context("Select an insert first")?.slot;
                let part = self.insert_part(n, slot);
                let (owner, part) = part.context("This insert is gone")?;
                return self.part_turn(owner, part);
            }
            Key::Solo if self.solo_ends() => return self.mixer_do(Key::SoloOnly),
            Key::Solo if self.phones.solo => {
                strip.context("The master has no mute or solo")?;
                return self.cue_here();
            }
            Key::Mute | Key::Solo => {
                let s = strip.context("The master has no mute or solo")?;
                match (s.lane, k) {
                    (Lane::Track(i), Key::Mute) => self.action(Mute(i))?,
                    (Lane::Track(i), _) => self.action(Solo(i))?,
                    _ => {
                        let id = s.bus().context("This folder has no bus")?;
                        let label = if k == Key::Mute {
                            "Mute bus"
                        } else {
                            "Solo bus"
                        };
                        self.bus_change(id, label, |b| {
                            let on = if k == Key::Mute {
                                &mut b.mute
                            } else {
                                &mut b.solo
                            };
                            *on = !*on;
                            Ok(())
                        })?;
                    }
                }
            }
            Key::Arm => match strip.map(|s| s.lane) {
                Some(Lane::Track(i)) => {
                    self.grid_tidy();
                    return self.arm(i);
                }
                _ => bail!("Only tracks can be armed"),
            },
            Key::Fold => {
                let s = strip.context("Select a folder first")?;
                let Lane::Folder(k, _) = s.lane else {
                    bail!("Select a folder first");
                };
                let id = self.now.session.folders[k].id;
                return self.fold_toggle(id);
            }
            Key::Reset => return self.mixer_reset(),
            Key::Clear => {
                self.clear_marks(true, true);
                return Ok(());
            }
            Key::AddSend => {
                let s = strip.context("The master has no sends")?;
                let owner = s.lane;
                let all = match owner {
                    Lane::Track(i) if self.arrange.tracks.contains(&i) => self.arrange.tracks.clone(),
                    _ => vec![],
                };
                self.arrange_change("Add send", |s| {
                    add_send(s, owner)?;
                    send_along(s, owner, &all)
                })?;
                self.mixer_refresh();
                let sends = self.mixer.strips.get(n).map_or(0, |s| s.sends.len());
                self.mixer.spot = Spot::Send(sends.saturating_sub(1));
            }
            Key::RemoveSend | Key::Tap => {
                let s = strip.context("Select a send first")?;
                let Spot::Send(at) = self.mixer.spot else {
                    bail!("Select a send first");
                };
                let bus = s.sends.get(at).context("Select a send first")?.0;
                let lane = s.lane;
                let label = if k == Key::Tap {
                    "Send tap"
                } else {
                    "Remove send"
                };
                self.arrange_change(label, |s| {
                    let list = sends_mut(s, lane)?;
                    if k == Key::Tap {
                        let x = list.iter_mut().find(|x| x.bus == bus);
                        let x = x.context("This send is gone")?;
                        x.pre = !x.pre;
                    } else {
                        list.retain(|x| x.bus != bus);
                    }
                    Ok(())
                })?;
                if k == Key::RemoveSend {
                    self.mixer.spot = Spot::Volume;
                }
            }
            Key::Bypass => {
                let s = strip.context("Select an insert first")?;
                let Spot::Insert(at) = self.mixer.spot else {
                    bail!("Select an insert first");
                };
                let slot = s.inserts.get(at).context("Select an insert first")?.slot;
                let lane = s.lane;
                if let (Slot::Player(n), Lane::Track(i)) = (slot, lane) {
                    return self.arrange_change("Insert on or off", |s| {
                        let p = s.tracks[i].lane.players.get_mut(n);
                        let p = p.context("This insert is gone")?;
                        p.on = !p.on;
                        Ok(())
                    });
                }
                if let (Slot::Nested(way, item), Some(i)) = (slot, lane.track()) {
                    self.now.track = i;
                    let row = self
                        .tree_whole(i)
                        .into_iter()
                        .find(|r| (r.way, r.item) == (way, item));
                    self.nest_switch(vec![row.context("This insert is gone")?])?;
                    self.mixer_say();
                    return Ok(());
                }
                self.arrange_change("Insert on or off", |s| {
                    let (sound, track) = rack_of(s, lane)?;
                    match (slot, track) {
                        (Slot::Module(k), _) => {
                            let m = sound.modules.get_mut(k).context("This insert is gone")?;
                            // One that is silent because all are switched off is
                            // switched on together with them.
                            m.on = !(m.on && sound.enabled);
                            sound.enabled |= m.on;
                        }
                        (Slot::Nested(_, Item::Module(id)), None) => {
                            let enabled = sound.enabled;
                            let i = sound.index_of(id).context("This insert is gone")?;
                            let m = sound.module_mut(i).context("This insert is gone")?;
                            m.on = !(m.on && enabled);
                            sound.enabled = true;
                        }
                        (Slot::Patch, Some((.., patch))) => patch.enabled = !patch.enabled,
                        (Slot::Device(k), Some((chain, ..))) => {
                            let d = chain.get_mut(k).context("This insert is gone")?;
                            d.enabled = !d.enabled;
                        }
                        (Slot::Plugin, Some((_, bypass, _))) => *bypass = !*bypass,
                        _ => bail!("This insert is gone"),
                    }
                    Ok(())
                })?;
            }
            Key::Carry(d) => {
                let Spot::Insert(at) = self.mixer.spot else {
                    bail!("Select an insert first");
                };
                let slot = strip
                    .as_ref()
                    .and_then(|s| Some((s.inserts.get(at)?.slot, s.lane)));
                let slot = slot.and_then(|(slot, lane)| Some((slot, lane.track()?)));
                if let Some((Slot::Nested(way, item), i)) = slot {
                    self.now.track = i;
                    self.tree_go(way, item);
                    return self.nest_shift(d);
                }
                // Past what is inside of its neighbours.
                let inserts = strip.as_ref().map_or(&[][..], |s| &s.inserts);
                let mut to = at as i32 + d;
                while inserts.get(to.max(0) as usize).is_some_and(|i| i.depth > 0) && to > 0 {
                    to += d;
                }
                ensure!(to >= 0, "Already the first insert");
                self.mixer_carry(n, at, to as usize)?;
                self.mixer.spot = Spot::Insert(to as usize);
            }
            Key::Open if matches!(self.mixer.spot, Spot::Knob(_) | Spot::Page) => {
                return self.knobs_open();
            }
            Key::Open => {
                let s = strip.context("Select an insert first")?;
                let Spot::Insert(at) = self.mixer.spot else {
                    bail!("Select an insert first");
                };
                let slot = s.inserts.get(at).context("Select an insert first")?.slot;
                return self.open_insert(s.lane, slot);
            }
        }
        self.mixer_say();
        Ok(())
    }
    /// Show the page where an insert is edited.
    fn open_insert(&mut self, lane: Lane, slot: Slot) -> Result<()> {
        if self.layout.mixing() {
            self.layout_show(layout::Kind::Arrange)?;
        }
        match (lane, slot) {
            (Lane::Track(_), Slot::Device(k)) => {
                self.mix.set_device(k);
                self.action(Action::Tab(Tab::Devices))?;
            }
            (Lane::Track(i) | Lane::Layer(i, _) | Lane::Pad(i, ..), Slot::Nested(way, item)) => {
                self.now.track = i;
                self.tree_go(way, item);
                let row = self.chosen_device().context("This insert is gone")?;
                self.nest_show(&row)?;
            }
            (Lane::Track(i), Slot::Module(k)) => {
                self.walk_to(Path::default());
                let s = &self.now.session.tracks[i].lane.sound;
                self.open_device(outer(s, k)?)?;
            }
            (Lane::Track(_), Slot::Patch) => self.action(Action::Tab(Tab::Tools(11)))?,
            (Lane::Track(i), Slot::Plugin | Slot::Player(_)) => {
                let l = &self.now.session.tracks[i].lane;
                let p = match slot {
                    Slot::Player(n) => l.players.get(n).map(|p| &p.plugin),
                    _ => l.plugin.as_ref(),
                };
                let uid = p.context("This insert is gone")?.uid();
                self.show_plugin(uid)?;
            }
            (Lane::Folder(_, id) | Lane::Bus(id), slot) => {
                let b = self.now.session.routing.bus(id);
                let b = b.context("This folder has no bus")?;
                let at = match slot {
                    Slot::Module(k) => outer(&b.effects, k)?,
                    Slot::Nested(_, Item::Module(id) | Item::Chain(id, _)) => {
                        let at = b.effects.index_of(id);
                        at.context("This insert is gone")?
                    }
                    _ => bail!("This insert is gone"),
                };
                self.open_bus_device(id, at)?;
            }
            (Lane::Stem(_), _) => bail!("A stem type has no inserts of its own"),
            (Lane::Layer(..) | Lane::Pad(..), _) => bail!("This insert is gone"),
        }
        self.status = say("Insert opened   •   2 returns to the mixer").into();
        Ok(())
    }
    fn mixer_carry(&mut self, n: usize, from: usize, to: usize) -> Result<()> {
        let s = self.mixer.strips.get(n).context("This strip is gone")?;
        let slot = |k: usize| s.inserts.get(k).map(|i| i.slot);
        let (a, b) = (slot(from), slot(to));
        let lane = s.lane;
        if let (Some(a), Some(b), Some(i)) = (a, b, lane.track()) {
            if matches!((a, b), (Slot::Nested(..), _) | (_, Slot::Nested(..))) {
                return self.nested_carry(i, a, b, to > from);
            }
        }
        let words = "Modules stay before devices. Move it among its own kind";
        let (a, b) = a.zip(b).context("Already the last insert")?;
        self.arrange_change("Move insert", |s| {
            let (sound, track) = rack_of(s, lane)?;
            match (a, b, track) {
                (Slot::Module(a), Slot::Module(b), _) => {
                    let m = sound.modules.remove(a);
                    sound.modules.insert(b, m);
                }
                (Slot::Device(a), Slot::Device(b), Some((chain, ..))) => {
                    let d = chain.remove(a);
                    chain.insert(b, d);
                }
                (Slot::Nested(..), ..) | (_, Slot::Nested(..), _) => {
                    bail!("Drag devices inside of others on the Devices tab")
                }
                _ => bail!(words),
            }
            Ok(())
        })
    }
    pub(super) fn bus_change(
        &mut self,
        id: u16,
        label: &str,
        edit: impl FnOnce(&mut Bus) -> Result<()>,
    ) -> Result<()> {
        self.arrange_change(label, |s| {
            let b = s.routing.buses.iter_mut().find(|b| b.id == id);
            edit(b.context("This bus is gone")?)
        })
    }
    /// Turn the part with the focus by a step.
    fn mixer_turn(&mut self, d: i32, fine: bool) -> Result<()> {
        let n = self.mixer.at;
        let by = if fine { 0.1 } else { 1. } * d as f64;
        let louder = |g: f64| {
            let db = 20. * g.max(1e-4).xlog10() + by;
            if db < -72. {
                0.
            } else {
                10f64.xpowf(db / 20.).min(2.)
            }
        };
        let Some(s) = self.mixer.strips.get(n) else {
            match self.mixer.spot {
                Spot::Desk(k) => return self.desk_turn(&Master::PARAMS[k], d, fine),
                Spot::Law => return self.law_step(d),
                _ => {}
            }
            let base = self.now.clone();
            let m = louder(self.now.session.master as f64).min(1.5);
            self.now.session.master = m as f32;
            self.commit(base);
            self.update_mix();
            return Ok(());
        };
        let lane = s.lane;
        match self.mixer.spot {
            Spot::Volume | Spot::Pan | Spot::Send(_) => {
                let (owner, param) = self.mixer_focused().context("This folder has no bus")?;
                let info = auto::info(&self.now.session, owner, &param);
                let scale = info.context("This control is gone")?.scale;
                let now = auto::read(&self.now.session, owner, &param).unwrap_or(0.);
                let next = match self.mixer.spot {
                    Spot::Pan => (now as f64 + by * 0.025).clamp(0., 1.) as f32,
                    Spot::Volume if matches!(lane, Lane::Pad(..)) => {
                        scale.norm((scale.plain(now) + by).clamp(-60., 12.))
                    }
                    _ => scale.norm(louder(scale.plain(now))),
                };
                if param.played() {
                    return self.part_put(owner, param, next);
                }
                let base = self.now.clone();
                auto::write(&mut self.now.session, owner, &param, next)?;
                self.commit(base);
                match (lane, self.mixer.spot) {
                    (Lane::Track(_) | Lane::Stem(_), Spot::Volume | Spot::Pan) => self.update_mix(),
                    _ => self.rebuild()?,
                }
                Ok(())
            }
            Spot::Output => match lane {
                Lane::Track(_) => {
                    self.arrange.folder = None;
                    self.inspect_step(Field::Output, d)
                }
                Lane::Folder(_, id) | Lane::Bus(id) => {
                    self.ask_channels(false);
                    let s = &self.now.session;
                    let now = s.routing.bus(id).map_or(Output::Master, |b| b.output);
                    let next = self.next_output(s, now, d, Some(id))?;
                    self.bus_change(id, "Bus output", |b| {
                        b.output = next;
                        Ok(())
                    })
                }
                Lane::Stem(_) => bail!("A stem type has no output of its own"),
                Lane::Layer(..) | Lane::Pad(..) => {
                    bail!("Layers and pads are heard with their track")
                }
            },
            Spot::Group => {
                ensure!(matches!(lane, Lane::Track(_)), "Only tracks have groups");
                self.inspect_step(Field::Group, d)
            }
            Spot::Insert(_) => self.mixer_do(Key::Bypass),
            Spot::Knob(_) => self.knob_step(d, fine),
            Spot::Page => self.knobs_turn(d),
            Spot::Desk(_) | Spot::Law => bail!("Go to the master strip first"),
        }
    }
    /// Unity gain, or the middle.
    fn mixer_reset(&mut self) -> Result<()> {
        let n = self.mixer.at;
        if n == self.mixer.strips.len() {
            if let Spot::Desk(k) = self.mixer.spot {
                return self.desk_reset(&Master::PARAMS[k]);
            }
            let base = self.now.clone();
            self.now.session.master = 1.;
            self.commit(base);
            self.update_mix();
            return Ok(());
        }
        if let Spot::Knob(k) = self.mixer.spot {
            return self.knob_reset(k);
        }
        let (owner, param) = self
            .mixer_focused()
            .context("Move to a fader, a pan or a send first")?;
        let info = auto::info(&self.now.session, owner, &param);
        let scale = info.context("This control is gone")?.scale;
        // The gain of a pad is one of decibels.
        let level = !param.played() && self.mixer.spot != Spot::Pan;
        let plain = if level { 1. } else { 0. };
        if param.played() {
            self.part_put(owner, param, scale.norm(plain))?;
            self.mixer_say();
            return Ok(());
        }
        let base = self.now.clone();
        auto::write(&mut self.now.session, owner, &param, scale.norm(plain))?;
        self.commit(base);
        self.rebuild()?;
        self.update_mix();
        self.mixer_say();
        Ok(())
    }
    /// The master's own controls move while clips play, also back to rest.
    fn desk_ahead(&self, k: Key) -> bool {
        let m = &self.mixer;
        let own = matches!(m.spot, Spot::Desk(_));
        k == Key::Reset && own && m.at == m.strips.len()
    }
    fn mixer_name(&mut self, n: usize) -> Result<()> {
        let s = self.mixer.strips.get(n).context("This strip is gone")?;
        let name = s.name.clone();
        match s.lane {
            Lane::Bus(id) => {
                self.enter(entry::What::Bus(id), "Name of this bus", name, "");
                Ok(())
            }
            Lane::Stem(_) => self.mixer_do(Key::Fold),
            Lane::Layer(..) => self.nest_rename(),
            // Its name is that of its sound, which its page has.
            Lane::Pad(_, way, _) => self.open_insert(s.lane, Slot::Nested(way, Item::Instrument)),
            _ => self.rename_row(),
        }
    }
    pub(super) fn mixer_refusal(&self, k: Key) -> Option<&'static str> {
        let m = &self.mixer;
        let s = m.strips.get(m.at);
        let views = matches!(
            k,
            Key::Strip(_) | Key::Edge(_) | Key::Spot(_) | Key::Open | Key::Fold | Key::Clear
        );
        if !views && self.capturing() && !self.mixer_writes(k) {
            return Some(commands::TAKING);
        }
        let level = matches!(
            k,
            Key::Turn(_)
                | Key::Fine(_)
                | Key::Mute
                | Key::Solo
                | Key::SoloOnly
                | Key::Cue
                | Key::Side(_)
                | Key::Arm
        );
        let level = level || self.desk_ahead(k) || matches!(k, Key::Rest | Key::RestStrip);
        if self.live.running && !views && !level {
            return Some(commands::LIVE);
        }
        if m.group(m.at).is_some() {
            return self.stem_strip_refusal(k);
        }
        if s.is_some_and(|s| s.lane.inner()) || k == Key::Fold {
            if let Some(no) = self.inner_refusal(k) {
                return Some(no);
            }
        }
        let insert = matches!(m.spot, Spot::Insert(_));
        let own = matches!(
            k,
            Key::Mute
                | Key::Solo
                | Key::SoloOnly
                | Key::SoloSafe
                | Key::AddSend
                | Key::Cue
                | Key::Side(_)
                | Key::RestStrip
        );
        match k {
            _ if own && s.is_none() => Some("Select a strip first"),
            _ if own && s.is_some_and(|s| !s.sounds()) => Some("This folder has no bus"),
            Key::AddSend if self.now.session.routing.buses.len() >= routing::MAX_BUSES => {
                Some("All buses are in use")
            }
            Key::Arm if !s.is_some_and(|s| matches!(s.lane, Lane::Track(_))) => {
                Some("Only tracks can be armed")
            }
            Key::Fold if !s.is_some_and(|s| s.lane.inner() || s.folded.is_some()) => {
                Some("Select a folder first")
            }
            Key::Open if matches!(m.spot, Spot::Knob(_) | Spot::Page) => None,
            Key::Bypass | Key::Rest | Key::Open if s.is_none() || !insert => {
                Some("Select an insert first")
            }
            Key::Carry(_) if s.is_none() || !insert => Some("Select an insert first"),
            Key::RemoveSend | Key::Tap if s.is_none() || !matches!(m.spot, Spot::Send(_)) => {
                Some("Select a send first")
            }
            _ => None,
        }
    }
}
fn sends_mut(s: &mut Session, lane: Lane) -> Result<&mut Vec<Send>> {
    match lane {
        Lane::Track(i) => {
            let t = s.tracks.get_mut(i).context("This track is gone")?;
            Ok(&mut t.lane.routing.sends)
        }
        Lane::Folder(_, id) | Lane::Bus(id) => {
            let b = s.routing.buses.iter_mut().find(|b| b.id == id);
            Ok(&mut b.context("This folder has no bus")?.sends)
        }
        Lane::Stem(_) => bail!("A stem type has no sends of its own"),
        Lane::Layer(i, way) => {
            let t = s.tracks.get_mut(i).context("This track is gone")?;
            let l = t.lane.within_mut(way.path());
            Ok(&mut l.context("This layer is gone")?.routing.sends)
        }
        Lane::Pad(..) => bail!("This pad has no chain yet"),
    }
}
/// The other chosen tracks go to the bus that the last send of this one goes to.
fn send_along(s: &mut Session, lane: Lane, tracks: &[usize]) -> Result<()> {
    let Some(send) = sends_mut(s, lane)?.last().cloned() else {
        return Ok(());
    };
    for other in tracks.iter().map(|i| Lane::Track(*i)) {
        let sends = sends_mut(s, other)?;
        if sends.iter().all(|x| x.bus != send.bus) {
            ensure!(sends.len() < MAX_SENDS, "Up to {MAX_SENDS} sends", MAX_SENDS);
            sends.push(send);
        }
    }
    routing::check(s)
}
/// Feed the next bus that nothing keeps from being fed, or a new return.
pub(super) fn add_send(s: &mut Session, lane: Lane) -> Result<()> {
    let old: Vec<u16> = sends_mut(s, lane)?.iter().map(|x| x.bus).collect();
    ensure!(old.len() < MAX_SENDS, "Up to {MAX_SENDS} sends", MAX_SENDS);
    let folders: Vec<u16> = s.folders.iter().map(|f| f.bus).collect();
    // Returns before the buses of folders, which already hold tracks.
    let mut ids: Vec<u16> = s.routing.buses.iter().map(|b| b.id).collect();
    ids.sort_by_key(|id| folders.contains(id));
    let own = match lane {
        Lane::Folder(_, id) | Lane::Bus(id) => id,
        _ => 0,
    };
    for bus in ids {
        if old.contains(&bus) || bus == own || folders.contains(&bus) {
            continue;
        }
        let send = Send {
            bus,
            level: 0.5,
            pre: false,
        };
        sends_mut(s, lane)?.push(send);
        if routing::check(s).is_ok() {
            return Ok(());
        }
        sends_mut(s, lane)?.pop();
    }
    let n = s.routing.buses.len() + 1;
    let bus = s.routing.add(&told!("Return {n}", n))?;
    sends_mut(s, lane)?.push(Send {
        bus,
        level: 0.5,
        pre: false,
    });
    Ok(())
}
/// The place in reading order, which counts those inside splits, of a device
/// outside of them.
fn outer(s: &audio::sound::Patch, k: usize) -> Result<usize> {
    let id = s.modules.get(k).context("This insert is gone")?.id;
    s.index_of(id).context("This insert is gone")
}
type Rack<'a> = (
    &'a mut audio::sound::Patch,
    Option<(
        &'a mut Vec<Device>,
        &'a mut bool,
        &'a mut audio::modular::Patch,
    )>,
);
fn rack_of(s: &mut Session, lane: Lane) -> Result<Rack<'_>> {
    match lane {
        Lane::Track(i) => {
            let l = &mut s.tracks.get_mut(i).context("This track is gone")?.lane;
            let track = (&mut l.chain, &mut l.bypass, &mut l.modular);
            Ok((&mut l.sound, Some(track)))
        }
        Lane::Folder(_, id) | Lane::Bus(id) => {
            let b = s.routing.buses.iter_mut().find(|b| b.id == id);
            Ok((&mut b.context("This folder has no bus")?.effects, None))
        }
        Lane::Stem(_) => bail!("A stem type has no inserts of its own"),
        Lane::Layer(..) | Lane::Pad(..) => bail!("This insert is gone"),
    }
}

#[cfg(test)]
#[path = "mixer_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "size_tests.rs"]
pub(super) mod size_tests;
