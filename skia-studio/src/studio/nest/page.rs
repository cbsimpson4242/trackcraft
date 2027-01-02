// SPDX-License-Identifier: GPL-3.0-or-later
//! The page of an instrument container: how it chooses and mixes, the chosen
//! layer, and a small mixer for all of them. Containers of sound devices and
//! note effects have the same mixer on their own pages, and those with four
//! corners the same pad.
use super::{
    edits::New,
    tree::{cell_name, plays, Item},
    *,
};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        sound::Kind as Sound,
    },
    bridge::Tool,
    session::{
        notefx,
        rig::{Kind, Rig, EDGES},
    },
};
use envelope::Hold;
use session::notefx::nest::layer;

/// What a control of the page does.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Which,
    Kind,
    On,
    Layer,
    /// A setting, by its address from the track.
    Set(Param),
    LayerOn,
    Solo,
    Pad,
    Add,
    Remove,
    Shift(i32),
    Plays,
    Open,
    Unwrap,
}
/// A layer as the small mixer shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub name: String,
    pub on: bool,
    /// Deactivated.
    pub off: bool,
    pub chosen: bool,
    pub item: (Way, Item),
    /// Level, and place from left to right.
    pub level: Option<Param>,
    pub pan: Option<Param>,
    pub mute: Option<Param>,
    /// Settings of layers have one, and instruments a switch of their own.
    pub solo: Option<Param>,
    pub soloed: bool,
}
/// Parts of a strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Name,
    Level,
    Pan,
    Mute,
    Solo,
}

fn tool(group: &'static str, label: &str, value: impl ToString, active: bool) -> Tool {
    Tool {
        group,
        label: label.into(),
        value: value.to_string(),
        active,
        level: 0.,
    }
}
fn on(x: bool, off: bool) -> &'static str {
    match x {
        _ if off => "Deactivated",
        true => "On",
        false => "Off",
    }
}
/// Headings and labels of every setting that a container can have, with what a
/// right click does.
pub fn settings() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut out: Vec<(&str, &str, &str)> = vec![];
    for kind in Kind::ALL {
        for s in Rig::new(kind).specs() {
            let right = match s.unit {
                crate::audio::sound::Unit::Choice(_) => "goes back one",
                _ => "",
            };
            if !out.iter().any(|x| x.1 == s.name) {
                out.push((SETTINGS, s.name, right));
            }
        }
    }
    out
}
pub const SETTINGS: &str = "Mix and choice";
const NO_RIG: &str = "This track has no instrument container. Alt+Insert adds one";

impl Studio {
    /// The container that the page is about: the way to the chain that has it,
    /// and the chosen one of its own chains.
    pub fn container(&self) -> Option<(Way, &Rig, usize)> {
        let t = self.now.session.tracks.get(self.now.track)?;
        let way = self.way();
        let rig = |w: Way| t.lane.within(w.path())?.rig.as_deref();
        let cursor = self.nest.cursor.filter(|_| self.nest.of == self.now.track);
        if let Some((w, Item::Cell(id))) = cursor {
            if let Some((r, i)) = rig(w).and_then(|r| Some((r, r.index(id)?))) {
                return Some((w, r, i));
            }
        }
        if let Some(r) = rig(way) {
            return Some((way, r, 0));
        }
        let (out, id) = way.out()?;
        let r = rig(out)?;
        Some((out, r, r.index(id)?))
    }
    /// It is in front.
    pub fn container_open(&self) -> bool {
        self.midi.inst.rack()
            && self.tab == Tab::Tools(3)
            && self.control_page().is_none()
            && self.midi.fx.page.is_none()
            && !self.midi.expression
            && self.container().is_some()
    }
    pub fn open_container(&mut self) -> Result<()> {
        ensure!(!self.midi_recording(), "Stop MIDI recording first");
        ensure!(self.container().is_some(), NO_RIG);
        self.action(Action::Tab(Tab::Tools(3)))?;
        self.midi.expression = false;
        self.midi.inst.show_rack();
        self.status = "Container   •   Layer chooses a chain   •   F4 closes".into();
        Ok(())
    }
    fn container_rows(&self) -> Vec<(Tool, Do)> {
        let Some((way, r, at)) = self.container() else {
            return vec![];
        };
        let l = self.lane_at(way).ok();
        let owner = Owner::Track(self.now.track);
        let set = |group, name: &str, p: Param| {
            let p = p.under(way);
            let v = self.nest_value(&p);
            let text = auto::info(&self.now.session, owner, &p).map(|i| i.scale.show(v));
            let mut t = tool(group, name, text.unwrap_or("-".into()), false);
            t.level = v;
            (t, Do::Set(p))
        };
        let every = self.containers();
        let place = every.iter().position(|w| *w == way).unwrap_or(0);
        let which = format!("{} of {}", place + 1, every.len());
        const HEAD: &str = "Container";
        let mut out = vec![
            (tool(HEAD, "Container", which, false), Do::Which),
            (tool(HEAD, "Type", r.kind.name(), false), Do::Kind),
            (
                tool(HEAD, "Use container", on(r.on, r.off), r.on && !r.off),
                Do::On,
            ),
            (tool(HEAD, "Unwrap", "", false), Do::Unwrap),
        ];
        for (k, s) in r.specs().iter().enumerate() {
            let mut row = set(SETTINGS, s.name, Param::Rig(k as u8));
            if (r.kind, s.name) == (Kind::Selector, "Layer") {
                let v = r.params[k].round().max(1.) as usize;
                if let Some(l) = l.filter(|_| v <= r.cells.len()) {
                    row.0.value = cell_name(l, r, v - 1);
                }
            }
            out.push(row);
        }
        const LAYER: &str = "Layer";
        let layers = r.cells.len();
        let Some(c) = r.cells.get(at) else {
            out.push((tool(LAYER, "Add layer", "None yet", false), Do::Add));
            return out;
        };
        let inner = |p: Param| Param::Within {
            cell: c.id,
            param: Box::new(p),
        };
        let name = l.map_or(String::new(), |l| cell_name(l, r, at));
        let place = match layers {
            1 => name,
            _ => format!("{} of {layers}, {name}", at + 1),
        };
        out.extend([
            (tool(LAYER, "Layer", place, false), Do::Layer),
            (
                tool(LAYER, "Use layer", on(c.on, c.off), c.on && !c.off),
                Do::LayerOn,
            ),
            set(LAYER, "Level", inner(Param::Volume)),
            set(LAYER, "Pan", inner(Param::Balance)),
            set(LAYER, "Mute", inner(Param::Mute)),
            (
                tool(LAYER, "Solo", on(c.lane.solo, false), c.lane.solo),
                Do::Solo,
            ),
        ]);
        const NOTES: &str = "Notes it plays";
        for (edge, name) in EDGES.iter().enumerate() {
            let edge = edge as u8;
            out.push(set(NOTES, name, Param::Edge { cell: c.id, edge }));
        }
        if let Some(pad) = c.pad {
            out.push((tool(NOTES, "Pad", pad + 1, false), Do::Pad));
        }
        const CHAIN: &str = "Chain";
        out.extend([
            (tool(CHAIN, "Instrument", plays(&c.lane), false), Do::Plays),
            (tool(CHAIN, "Show devices", "", false), Do::Open),
            (tool(CHAIN, "Add layer", layers, false), Do::Add),
            (tool(CHAIN, "Remove layer", "", false), Do::Remove),
            (tool(CHAIN, "Move earlier", "", false), Do::Shift(-1)),
            (tool(CHAIN, "Move later", "", false), Do::Shift(1)),
        ]);
        out
    }
    /// Why the page has no such control now.
    pub(in crate::studio) fn container_missing(
        &self,
        g: &str,
        label: &str,
    ) -> Option<&'static str> {
        if self.container().is_none() {
            return Some(NO_RIG);
        }
        let rows = self.container_rows();
        let some = rows.iter().any(|(t, _)| t.group == g && t.label == label);
        (!some).then_some("This container has no such control")
    }
    pub(in crate::studio) fn container_tools(&self) -> Vec<Tool> {
        self.container_rows().into_iter().map(|r| r.0).collect()
    }
    pub(in crate::studio) fn container_param(&self, i: usize) -> Option<Param> {
        match self.container_rows().into_iter().nth(i)?.1 {
            Do::Set(p) => Some(p),
            _ => None,
        }
    }
    /// The chains of the track that have a container.
    fn containers(&self) -> Vec<Way> {
        let t = self.now.session.tracks.get(self.now.track);
        let all = t.map(|t| t.lane.walk()).unwrap_or_default();
        let some = all.into_iter().filter(|(_, _, l)| l.rig.is_some());
        some.map(|x| x.0).collect()
    }
    pub(in crate::studio) fn container_tool(&mut self, i: usize, d: i32) -> Result<()> {
        let act = self.container_rows().into_iter().nth(i);
        let act = act.context("Unknown control")?.1;
        let (way, r, at) = self.container().context("This container is gone")?;
        let fine = self.midi.roll.mods.ctrl;
        let layer = r.cells.get(at).map(|c| c.id);
        let gone = "This layer is gone";
        match act {
            Do::Set(p) => self.nest_step(p, d, fine),
            Do::Which => {
                let all = self.containers();
                let now = all.iter().position(|w| *w == way).unwrap_or(0);
                let row = |i: usize| {
                    let rig = self.lane_at(all[i]).ok().and_then(|l| l.rig.as_ref());
                    let kind = rig.map_or("", |r| r.kind.name());
                    choices::Row::new(format!("{} {kind}", i + 1)).id(i as u64)
                };
                let next = all[choices::pick(now, d, all.len(), row)?];
                self.tree_go(next, Item::Rig);
                Ok(())
            }
            Do::Kind => {
                let kind = r.kind;
                let all: Vec<Kind> = Kind::ALL
                    .into_iter()
                    .filter(|k| {
                        let same = k.beside() == kind.beside() && *k != Kind::Pads;
                        same && k.room().contains(&r.cells.len().max(*k.room().start()))
                    })
                    .collect();
                ensure!(
                    kind != Kind::Pads && all.len() > 1,
                    "Unwrap this container, or add another one instead"
                );
                let next = choices::turn(&all, &kind, d, |k| k.name())?;
                self.nest_change(&format!("Change to {}", next.name()), |t, _| {
                    t.retype_rig(way, next)?;
                    Ok(None)
                })
            }
            Do::On if r.off => self.container_wake(way, Item::Rig),
            Do::On => {
                let on = !r.on;
                let word = if on { "on" } else { "off" };
                self.nest_change(&format!("Container {word}"), |t, _| {
                    let l = t.lane.within_mut(way.path()).context(gone)?;
                    l.rig.as_mut().context(gone)?.on = on;
                    Ok(None)
                })
            }
            Do::Unwrap => {
                self.tree_go(way, Item::Rig);
                self.nest_unwrap()
            }
            Do::Layer => {
                let l = self.lane_at(way)?;
                let row = |i: usize| choices::Row::new(cell_name(l, r, i)).id(r.cells[i].id);
                let next = r.cells[choices::pick(at, d, r.cells.len(), row)?].id;
                self.tree_go(way, Item::Cell(next));
                self.tree_say();
                Ok(())
            }
            Do::LayerOn if r.cells.get(at).is_some_and(|c| c.off) => {
                self.container_wake(way, Item::Cell(layer.context(gone)?))
            }
            Do::LayerOn => self.layer_change(way, layer.context(gone)?, "Switch layer", |c| {
                c.on = !c.on;
            }),
            Do::Solo => self.solo_layer(way, layer.context(gone)?),
            Do::Pad => {
                let id = layer.context(gone)?;
                let used: Vec<u8> = r.cells.iter().filter_map(|c| c.pad).collect();
                let now = usize::from(r.cells[at].pad.unwrap_or(0));
                let all = crate::audio::instruments::PADS;
                let free = |i: usize| !used.contains(&(i as u8));
                let row = |i: usize| {
                    let why = (i != now && !free(i)).then_some("Another layer is on this pad");
                    choices::Row::new((i + 1).to_string()).refused(why)
                };
                let step = || Ok(choices::pass(now, d, all, free).unwrap_or(now));
                let pad = choices::choose(Some(now), all, row, step)?;
                self.layer_change(way, id, "Change pad", |c| c.pad = Some(pad as u8))
            }
            Do::Add => {
                let item = layer.map_or(Item::Rig, Item::Cell);
                self.tree_go(way, item);
                self.nest_add(New::Layer, Default::default())
            }
            Do::Remove => {
                self.tree_go(way, Item::Cell(layer.context(gone)?));
                self.nest_delete()
            }
            Do::Shift(by) => {
                self.tree_go(way, Item::Cell(layer.context(gone)?));
                self.nest_shift(by)
            }
            Do::Plays => {
                let id = layer.context(gone)?;
                self.walk_to(way.then(id));
                if self.lane().is_some_and(|l| l.rigged().is_some()) {
                    self.tree_go(way.then(id), Item::Rig);
                    return Ok(());
                }
                self.tree_go(way.then(id), Item::Instrument);
                match self.open_instrument() {
                    Ok(()) => Ok(()),
                    // The plain ones have their settings on the page itself.
                    Err(_) => self.action(Action::Tab(Tab::Tools(3))),
                }
            }
            Do::Open => {
                self.tree_go(way, Item::Cell(layer.context(gone)?));
                self.action(Action::Tab(Tab::Devices))
            }
        }
    }
    /// What is deactivated comes back before it is switched.
    fn container_wake(&mut self, way: Way, item: Item) -> Result<()> {
        self.item_rest(way, item, false)
    }
    fn layer_change(
        &mut self,
        way: Way,
        id: u16,
        label: &str,
        edit: impl FnOnce(&mut session::rig::Cell),
    ) -> Result<()> {
        self.nest_change(label, |t, _| {
            let l = t.lane.within_mut(way.path());
            let c = l.and_then(|l| l.rig.as_mut()).and_then(|r| r.cell_mut(id));
            edit(c.context("This layer is gone")?);
            Ok(None)
        })
    }

    // ---------------------------------------------------------------- settings

    /// A setting where its curve has it now, from 0 to 1.
    pub fn nest_value(&self, p: &Param) -> f32 {
        let owner = self.nest_owner();
        let now = self.curve_now(owner, p);
        let plain = || auto::read(&self.now.session, owner, p);
        now.or_else(plain).unwrap_or(0.)
    }
    /// Whose devices the pages show. A bus has them as well.
    pub(in crate::studio) fn nest_owner(&self) -> Owner {
        match self.tab {
            Tab::Tools(6) => self.sound_owner(),
            _ => Owner::Track(self.now.track),
        }
    }
    /// Turn a setting by a click.
    pub(super) fn nest_step(&mut self, p: Param, d: i32, fine: bool) -> Result<()> {
        let owner = self.nest_owner();
        let info = auto::info(&self.now.session, owner, &p).context("Control changed")?;
        let now = self.nest_value(&p);
        if let Some(to) = choices::settings::asked(&info.scale, now) {
            return self.nest_set(p, to?, Hold::Brief);
        }
        let next = match info.scale.steps() {
            0 if *p.inmost() == Param::Volume => {
                let db = 20. * (info.scale.plain(now) as f32).max(1e-3).xlog10();
                let db =
                    ((db * 10.).round() / 10. + if fine { 0.1 } else { 1. } * d as f32).min(6.);
                let gain = if db <= -60. { 0. } else { 10f32.xpowf(db / 20.) };
                info.scale.norm(gain as f64)
            }
            0 => ((now * 100.).round() / 100. + if fine { 0.01 } else { 0.05 } * d as f32)
                .clamp(0., 1.),
            // A switch goes back and forth.
            1 => 1. - now.round(),
            n => {
                let by = if fine || n < 32 { 1 } else { 12 };
                let next = (now * n as f32).round() + (d * by) as f32;
                match n < 32 && next != next.clamp(0., n as f32) {
                    true if d > 0 => 0.,
                    true => 1.,
                    false => next.clamp(0., n as f32) / n as f32,
                }
            }
        };
        self.nest_set(p, next, Hold::Brief)
    }
    fn nest_set(&mut self, p: Param, v: f32, how: Hold) -> Result<()> {
        ensure!(!self.capturing(), commands::TAKING);
        let owner = self.nest_owner();
        if self.armed() && self.play.is_some() {
            self.take_hold(owner, p, v, how);
            return Ok(());
        }
        ensure!(!self.live.running, commands::LIVE);
        // Both directions of a pad are one step of the history.
        let step = self.nest.turn.as_ref().and_then(|t| t.step);
        if step == Some(self.now.id) {
            self.midi.moved = Some((self.now.id, owner, p.clone()));
        }
        self.param_moved(owner, p, v)?;
        if let Some(t) = &mut self.nest.turn {
            t.step = Some(self.now.id);
        }
        Ok(())
    }

    /// The value of a setting in words.
    pub fn nest_shown(&self, p: &Param) -> String {
        let owner = self.nest_owner();
        let info = auto::info(&self.now.session, owner, p);
        info.map_or(String::new(), |i| i.scale.show(self.nest_value(p)))
    }

    // ------------------------------------------------------------------- mixer

    /// The layers of the container on show, on whichever page it is.
    pub fn strips(&self) -> Vec<Strip> {
        if self.container_open() {
            return self.cell_strips();
        }
        if self.tab == Tab::Tools(6) {
            return self.module_strips();
        }
        self.note_strips()
    }
    fn cell_strips(&self) -> Vec<Strip> {
        let Some((way, r, at)) = self.container() else {
            return vec![];
        };
        let Ok(l) = self.lane_at(way) else {
            return vec![];
        };
        let strip = |(i, c): (usize, &session::rig::Cell)| {
            let own = |p| {
                Some(
                    Param::Within {
                        cell: c.id,
                        param: Box::new(p),
                    }
                    .under(way),
                )
            };
            Strip {
                name: cell_name(l, r, i),
                on: c.on,
                off: c.off,
                chosen: i == at,
                item: (way, Item::Cell(c.id)),
                level: own(Param::Volume),
                pan: own(Param::Balance),
                mute: own(Param::Mute),
                solo: None,
                soloed: c.lane.solo,
            }
        };
        r.cells.iter().enumerate().map(strip).collect()
    }
    fn module_strips(&self) -> Vec<Strip> {
        let (_, Some(m)) = self.sound_at() else {
            return vec![];
        };
        let p = self.sound_patch();
        // A layer is shown among the others.
        let around = p.zip(p.and_then(|p| p.index_of(m.id))).and_then(|(p, i)| {
            let (id, _) = *p.path(i).last()?;
            p.module(p.index_of(id)?)
        });
        let (m, chosen) = match around.filter(|_| m.kind == Sound::Layer) {
            Some(around) => (around, Some(m.id)),
            None => (m, None),
        };
        if !m.kind.layered() {
            return vec![];
        }
        let way = self.sound_way();
        let strip = |(i, x): (usize, &crate::audio::sound::Module)| {
            let own = |param| {
                let p = Param::Module {
                    module: x.id,
                    kind: Sound::Layer,
                    param,
                };
                Some(p.under(way))
            };
            Strip {
                name: x.numbered(i),
                on: x.on,
                off: x.off,
                chosen: chosen == Some(x.id),
                item: (way, Item::Module(x.id)),
                level: own(0),
                pan: own(1),
                mute: own(2),
                solo: own(3),
                soloed: x.params[3] >= 0.5,
            }
        };
        m.chains[0].iter().enumerate().map(strip).collect()
    }
    fn note_strips(&self) -> Vec<Strip> {
        let Some(at) = self.fx_at().filter(|_| self.tab == Tab::Tools(3)) else {
            return vec![];
        };
        let Some(l) = self.lane() else { return vec![] };
        let Some(q) = &l.sequence else { return vec![] };
        let (ids, all) = (auto::note_ids(l), q.fx.all());
        let Some(d) = all.get(at) else { return vec![] };
        let around = (0..at)
            .rev()
            .find(|&i| i + all[i].count() > at && all[i].kind.layered());
        let (home, chosen) = match around.filter(|_| d.kind == notefx::Kind::Layer) {
            Some(i) => (i, Some(at)),
            None => (at, None),
        };
        if !all[home].kind.layered() {
            return vec![];
        }
        let mut out = vec![];
        let mut place = home + 1;
        for (i, x) in all[home].inside().iter().enumerate() {
            let own = |param: usize| {
                let p = Param::Notes {
                    effect: ids[place],
                    kind: notefx::Kind::Layer,
                    param: param as u16,
                };
                Some(p.under(self.way()))
            };
            out.push(Strip {
                name: x.numbered(i),
                on: x.on,
                off: x.off,
                chosen: chosen == Some(place),
                item: (self.way(), Item::Notes(ids[place])),
                level: own(layer::VELOCITY),
                pan: None,
                mute: own(layer::MUTE),
                solo: own(layer::SOLO),
                soloed: x.get(layer::SOLO) != 0,
            });
            place += x.count();
        }
        out
    }
    /// X and Y of the pad on the page, where there is one.
    pub fn corners(&self) -> Option<[Param; 2]> {
        let (way, r, _) = self.container().filter(|_| self.container_open())?;
        let of = |name: &str| r.specs().iter().position(|s| s.name == name);
        let own = |k: usize| Param::Rig(k as u8).under(way);
        (r.kind == Kind::Corners).then_some(())?;
        Some([own(of("X")?), own(of("Y")?)])
    }

    // ----------------------------------------------------------------- pointer

    /// The address behind a part of the mixer or the pad.
    pub(super) fn strip_param(&self, i: usize, k: Knob) -> Option<Param> {
        let s = self.strips().into_iter().nth(i)?;
        match k {
            Knob::Level => s.level,
            Knob::Pan => s.pan,
            Knob::Mute => s.mute,
            Knob::Solo => s.solo,
            Knob::Name => None,
        }
    }
    pub(super) fn strip_press(&mut self, i: usize, k: Knob, h: Hit, x: f32, y: f32) -> Result<()> {
        let s = self
            .strips()
            .into_iter()
            .nth(i)
            .context("Control changed")?;
        match k {
            Knob::Name => self.strip_choose(&s),
            Knob::Mute | Knob::Solo => {
                let p = self.strip_param(i, k);
                let Some(p) = p else {
                    let (way, Item::Cell(id)) = s.item else {
                        return Ok(());
                    };
                    return self.solo_layer(way, id);
                };
                if k == Knob::Solo && self.solo_ends() {
                    let all: Vec<Param> = self.strips().into_iter().filter_map(|s| s.solo).collect();
                    return self.solo_beside(&p, &all);
                }
                self.nest_step(p, 1, false)
            }
            Knob::Level | Knob::Pan => {
                let p = self.strip_param(i, k).context("Control changed")?;
                self.nest.turn = Some(Turn {
                    from: (x, y),
                    size: (h.w.max(20.), h.h.max(20.)),
                    start: [self.nest_value(&p), 0.],
                    params: [Some(p), None],
                    across: k == Knob::Pan,
                    moved: false,
                    step: None,
                });
                Ok(())
            }
        }
    }
    /// Back to the usual value, by a right click.
    pub(super) fn strip_reset(&mut self, i: usize, k: Knob) -> Result<()> {
        let Some(p) = self
            .strip_param(i, k)
            .filter(|_| matches!(k, Knob::Level | Knob::Pan))
        else {
            return Ok(());
        };
        let info = auto::info(&self.now.session, self.nest_owner(), &p);
        let info = info.context("Control changed")?;
        let rest = match (k, p.inmost()) {
            (_, Param::Volume) => 1.,
            // Velocity in percent.
            (Knob::Level, Param::Notes { .. }) => 100.,
            _ => 0.,
        };
        self.nest_set(p, info.scale.norm(rest), Hold::Brief)
    }
    fn strip_choose(&mut self, s: &Strip) -> Result<()> {
        let page = (self.container_open(), self.tab);
        self.tree_go(s.item.0, s.item.1);
        if page == (false, Tab::Tools(6)) {
            if let (Item::Module(id), Some(p)) = (s.item.1, self.sound_patch()) {
                // Of a bus as well.
                if let Some(i) = p.index_of(id) {
                    self.sound_choose(i);
                }
            }
        }
        self.status = format!("{} chosen", s.name);
        Ok(())
    }
    /// Both settings of the pad go where the pointer is.
    pub(super) fn corner_press(&mut self, h: Hit, x: f32, y: f32) -> Result<()> {
        let [across, up] = self.corners().context("Control changed")?;
        let at = |v: f32, from: f32, len: f32| ((v - from) / len.max(1.)).clamp(0., 1.);
        let start = [at(x, h.x, h.w), 1. - at(y, h.y, h.h)];
        self.nest.turn = Some(Turn {
            from: (x, y),
            size: (h.w.max(20.), h.h.max(20.)),
            start,
            params: [Some(across.clone()), Some(up.clone())],
            across: true,
            moved: true,
            step: None,
        });
        self.nest_set(across, start[0], Hold::Drag)?;
        self.nest_set(up, start[1], Hold::Drag)
    }
    /// A knob of the mixer or the pad follows the pointer.
    pub(super) fn turn_motion(&mut self, x: f32, y: f32) -> Result<bool> {
        let Some(t) = &mut self.nest.turn else {
            return Ok(false);
        };
        let (dx, dy) = (x - t.from.0, t.from.1 - y);
        t.moved |= dx.abs().max(dy.abs()) >= 2.;
        if !t.moved {
            return Ok(true);
        }
        let (dx, dy) = (dx / t.size.0, dy / t.size.1);
        let (start, params) = (t.start, t.params.clone());
        let fine = if self.midi.roll.mods.shift { 0.2 } else { 1. };
        let by = match params[1].is_some() || t.across {
            true => [dx, dy],
            false => [dy, dy],
        };
        for (k, p) in params.into_iter().enumerate() {
            if let Some(p) = p {
                self.nest_set(p, (start[k] + by[k] * fine).clamp(0., 1.), Hold::Drag)?;
            }
        }
        Ok(true)
    }
}
