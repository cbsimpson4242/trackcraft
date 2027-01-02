// SPDX-License-Identifier: GPL-3.0-or-later
//! The devices of a track as an indented list, in the order the sound takes.
//! Containers show what they hold below them, folded or not. The list is made
//! from the project whenever it is needed and keeps nothing but which rows are
//! folded, so it can never show what is no longer there.
use super::*;
use crate::{
    audio::{
        automation as auto,
        sound::{self, catalog, Module},
    },
    session::notefx::{self, nest as notes},
};

/// Any device of a track, together with the way to its chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    /// A note effect, by its identity.
    Notes(u16),
    /// A hosted note effect, by position.
    Player(usize),
    Instrument,
    /// The instrument container, and one of its chains.
    Rig,
    Cell(u16),
    /// The hosted instrument, or an effect as older projects have it.
    Plugin,
    Patch,
    /// A sound device, by its address.
    Module(u16),
    /// One of several chains in a device.
    Chain(u16, usize),
    /// A device of the older chain.
    Insert(usize),
}
/// Devices that can be neighbours in a list, and change places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Notes,
    Players,
    Cells,
    Modules,
    Inserts,
    /// There is only one of these.
    Single,
}
impl Item {
    pub fn family(self) -> Family {
        match self {
            Self::Notes(_) => Family::Notes,
            Self::Player(_) => Family::Players,
            Self::Cell(_) => Family::Cells,
            Self::Module(_) => Family::Modules,
            Self::Insert(_) => Family::Inserts,
            Self::Instrument | Self::Rig | Self::Plugin | Self::Patch | Self::Chain(..) => {
                Family::Single
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The chain it is in. That of a cell is the one around it.
    pub way: Way,
    pub item: Item,
    pub depth: usize,
    pub name: String,
    /// What it is, where the name does not say so.
    pub note: String,
    pub on: bool,
    /// Deactivated, which is more than switched off, and whether that is
    /// because of something it is in.
    pub off: bool,
    pub rests: bool,
    /// It has a switch.
    pub power: bool,
    /// Whether what it holds is hidden. None if it cannot hold anything.
    pub folded: Option<bool>,
}
impl Row {
    /// The chain that is on show with this row chosen.
    pub fn chain(&self) -> Way {
        match self.item {
            Item::Cell(id) => self.way.then(id),
            _ => self.way,
        }
    }
}

struct Walk<'a> {
    open: &'a dyn Fn(Way, Item, bool) -> bool,
    out: Vec<Row>,
}
impl Walk<'_> {
    fn row(&mut self, way: Way, item: Item, depth: usize, name: String, on: bool) -> &mut Row {
        self.out.push(Row {
            way,
            item,
            depth,
            name,
            note: String::new(),
            on,
            off: false,
            rests: false,
            power: true,
            folded: None,
        });
        self.out.last_mut().unwrap()
    }
    /// Whether the contents of a row are to be listed.
    fn opens(&mut self, usual: bool) -> bool {
        let Some(r) = self.out.last_mut() else {
            return false;
        };
        let open = (self.open)(r.way, r.item, usual);
        r.folded = Some(!open);
        open
    }
    fn lane(&mut self, l: &Lane, way: Way, depth: usize) {
        if let Some(q) = &l.sequence {
            let mut ids = auto::note_ids(l).into_iter();
            self.notes(&q.fx.0, way, depth, &mut ids, true);
        }
        for (i, p) in l.players.iter().enumerate() {
            self.row(way, Item::Player(i), depth, p.plugin.name(), p.on)
                .off = p.off;
        }
        let own = l.rigged().is_none();
        if l.sequence.is_none() && !l.notes.is_empty() && way == Way::default() {
            // The oldest projects have a synthesizer without settings of its own.
            let r = self.row(way, Item::Instrument, depth, "Synth".into(), true);
            r.power = false;
            r.note = "Instrument".into();
        }
        match (&l.sequence, &l.plugin) {
            (Some(_), Some(p)) if own && p.instrument() => {
                self.row(way, Item::Plugin, depth, p.name(), !l.bypass).off = l.rest.plugin;
            }
            (Some(q), _) if own => {
                let name = match &q.patch {
                    _ if l.mute_keys() => "No instrument".into(),
                    Some(p) => p.kind.name().into(),
                    None if q.sample.is_some() => "Sampler".into(),
                    None => format!("{:?}", q.instrument),
                };
                let r = self.row(way, Item::Instrument, depth, name, true);
                (r.power, r.off) = (false, l.rest.instrument && !l.mute_keys());
                r.note = "Instrument".into();
            }
            _ => {}
        }
        if let Some(rig) = &l.rig {
            let r = self.row(way, Item::Rig, depth, rig.title().into(), rig.on);
            r.off = rig.off;
            if !rig.name.is_empty() {
                r.note = rig.kind.name().into();
            }
            if self.opens(true) {
                for (i, c) in rig.cells.iter().enumerate() {
                    let name = cell_name(l, rig, i);
                    let r = self.row(way, Item::Cell(c.id), depth + 1, name, c.on);
                    r.off = c.off;
                    // Those of a pad go with it.
                    r.rests = !c.off && l.chain_rests(Way::default().then(c.id));
                    r.note = plays(&c.lane);
                    if self.opens(true) {
                        self.lane(&c.lane, way.then(c.id), depth + 2);
                    }
                }
            }
        }
        if !l.modular.nodes.is_empty() {
            self.row(way, Item::Patch, depth, "Patch".into(), l.modular.enabled)
                .off = l.rest.patch;
        }
        self.modules(&l.sound.modules, way, depth, l.sound.enabled, false);
        for (i, d) in l.chain.iter().enumerate() {
            self.row(
                way,
                Item::Insert(i),
                depth,
                format!("{:?}", d.fx),
                d.enabled,
            )
            .off = d.off;
        }
        // Behind everything else, as older projects have it.
        if let Some(p) = l.plugin.as_ref().filter(|p| !p.instrument()) {
            self.row(way, Item::Plugin, depth, p.name(), !l.bypass).off = l.rest.plugin;
        }
    }
    fn notes(
        &mut self,
        list: &[notefx::Device],
        way: Way,
        depth: usize,
        ids: &mut dyn Iterator<Item = u16>,
        shown: bool,
    ) {
        for (i, d) in list.iter().enumerate() {
            let id = ids.next().unwrap_or(d.id);
            let mut open = false;
            if shown {
                let name = match d.kind {
                    notefx::Kind::Layer => d.numbered(i),
                    _ => d.title().into(),
                };
                let r = self.row(way, Item::Notes(id), depth, name, d.on);
                r.off = d.off;
                if !d.name.is_empty() && d.kind != notefx::Kind::Layer {
                    r.note = d.kind.name().into();
                }
                open = d.kind.holds() && self.opens(true);
            }
            // Every device takes its identity, listed or not.
            self.notes(d.inside(), way, depth + 1, ids, open);
        }
    }
    fn modules(&mut self, list: &[Module], way: Way, depth: usize, on: bool, layers: bool) {
        for (i, m) in list.iter().enumerate() {
            let name = match layers {
                true => m.numbered(i),
                false => module_name(m),
            };
            let r = self.row(way, Item::Module(m.id), depth, name, m.on && on);
            r.off = m.off;
            if !m.name.is_empty() && !layers {
                r.note = catalog::title(m.kind).into();
            }
            if !m.contains() {
                continue;
            }
            let slots = !m.kind.slots().is_empty();
            let used = m.chains.iter().any(|c| !c.is_empty());
            if !self.opens(!slots || used) {
                continue;
            }
            if m.kind.layered() {
                self.modules(&m.chains[0], way, depth + 1, on, true);
                continue;
            }
            let names = m.chain_names();
            if let ([_], [list]) = (names.as_slice(), m.chains.as_slice()) {
                self.modules(list, way, depth + 1, on, false);
                continue;
            }
            for (n, name) in names.into_iter().enumerate() {
                let r = self.row(way, Item::Chain(m.id, n), depth + 1, name, m.on && on);
                r.power = false;
                r.note = "Chain".into();
                let inside = m.chains.get(n).map_or(&[][..], |c| c);
                if self.opens(true) {
                    self.modules(inside, way, depth + 2, on, false);
                }
            }
        }
    }
}
/// The name it was given, that of its plug-in, or that of its kind.
pub fn module_name(m: &Module) -> String {
    match (&m.hosted, m.name.as_str()) {
        (Some(p), "") => p.name(),
        (_, "") => catalog::title(m.kind).into(),
        (_, name) => name.into(),
    }
}
/// What plays the notes of a chain.
pub fn plays(l: &Lane) -> String {
    if let Some(r) = l.rigged() {
        return r.title().into();
    }
    if let Some(p) = l.instrument() {
        return p.name();
    }
    let patch = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
    patch.map_or_else(|| "Synth".into(), |p| p.kind.name().into())
}
/// What to call a chain of a container.
pub fn cell_name(l: &Lane, rig: &crate::session::rig::Rig, i: usize) -> String {
    use crate::session::rig::Kind;
    let Some(c) = rig.cells.get(i) else {
        return String::new();
    };
    if !c.lane.name.is_empty() {
        return c.lane.name.clone();
    }
    match (rig.kind, c.pad) {
        (Kind::Pads, Some(p)) => {
            let patch = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
            let pad = patch.and_then(|x| x.pads.get(p as usize));
            pad.map_or_else(
                || format!("Pad {}", p + 1),
                |x| format!("Pad {} {}", p + 1, x.name),
            )
        }
        (Kind::Corners, _) => {
            let all = sound::Kind::Corners.parts();
            all.get(i).map_or(String::new(), |s| s.to_string())
        }
        _ => format!("Layer {}", i + 1),
    }
}
/// What is in something deactivated rests with it.
fn settle(rows: &mut [Row]) {
    let mut around: Vec<bool> = vec![];
    for r in rows {
        around.truncate(r.depth);
        r.rests |= around.last() == Some(&true);
        around.push(r.off || r.rests);
    }
}
/// The devices of a track from the first note effect to the last effect.
/// `open` tells whether what a row holds is listed, if it is `usual` or not.
pub fn rows(l: &Lane, open: &dyn Fn(Way, Item, bool) -> bool) -> Vec<Row> {
    let mut w = Walk { open, out: vec![] };
    w.lane(l, Way::default(), 0);
    settle(&mut w.out);
    w.out
}
/// The same for any chain, whose rows say that they are on this way.
pub(super) fn lane_rows(l: &Lane, way: Way, open: &dyn Fn(Way, Item, bool) -> bool) -> Vec<Row> {
    let mut w = Walk { open, out: vec![] };
    w.lane(l, way, 0);
    settle(&mut w.out);
    w.out
}
/// The devices of a bus, in the same way.
pub fn sound_rows(p: &sound::Patch, open: &dyn Fn(Way, Item, bool) -> bool) -> Vec<Row> {
    let mut w = Walk { open, out: vec![] };
    w.modules(&p.modules, Way::default(), 0, p.enabled, false);
    settle(&mut w.out);
    w.out
}

impl Nest {
    /// Whether what a device of a track holds is listed.
    pub(super) fn opens(&self, track: usize, way: Way, item: Item, usual: bool) -> bool {
        let set = self.folds.get(&(track, way, item));
        set.copied().unwrap_or(usual)
    }
}
impl Studio {
    /// The list for the selected track.
    pub fn tree(&self) -> Vec<Row> {
        self.tree_of(self.now.track)
    }
    pub(in crate::studio) fn tree_of(&self, track: usize) -> Vec<Row> {
        let Some(t) = self.now.session.tracks.get(track) else {
            return vec![];
        };
        rows(&t.lane, &|way, item, usual| {
            self.nest.opens(track, way, item, usual)
        })
    }
    /// The chosen row. What is folded away or gone is stood in for by what is
    /// around it.
    pub fn tree_at(&self, rows: &[Row]) -> usize {
        let at = |way: Way, item: Item| rows.iter().position(|r| (r.way, r.item) == (way, item));
        let mut way = self.way();
        if let Some((w, item)) = self.nest.cursor.filter(|_| self.nest.of == self.now.track) {
            if let Some(i) = at(w, item) {
                return i;
            }
            way = w;
            // The devices around it, from the inside out.
            for item in self.around(w, item) {
                if let Some(i) = at(w, item) {
                    return i;
                }
            }
        }
        while let Some((out, id)) = way.out() {
            if let Some(i) = at(out, Item::Cell(id)).or_else(|| at(out, Item::Rig)) {
                return i;
            }
            way = out;
        }
        0
    }
    /// The containers around a device in its own chain.
    fn around(&self, way: Way, item: Item) -> Vec<Item> {
        let t = self.now.session.tracks.get(self.now.track);
        let Some(l) = t.and_then(|t| t.lane.within(way.path())) else {
            return vec![];
        };
        match item {
            Item::Module(id) => {
                let Some(i) = l.sound.index_of(id) else {
                    return vec![];
                };
                let path = l.sound.path(i).into_iter().rev();
                path.flat_map(|(id, n)| [Item::Chain(id, n), Item::Module(id)])
                    .collect()
            }
            Item::Chain(id, _) => {
                let mut out = vec![Item::Module(id)];
                out.extend(self.around(way, Item::Module(id)));
                out
            }
            Item::Notes(id) => {
                let ids = auto::note_ids(l);
                let Some(mut at) = ids.iter().position(|x| *x == id) else {
                    return vec![];
                };
                let all = l.sequence.as_ref().map(|q| q.fx.all()).unwrap_or_default();
                let mut out = vec![];
                // The one before that reaches as far as this is around it.
                for i in (0..at).rev() {
                    if i + all[i].count() > at {
                        out.push(Item::Notes(ids[i]));
                        at = i;
                    }
                }
                out
            }
            _ => vec![],
        }
    }
    /// Rows that belong together from where the choice began to where it is:
    /// neighbours in one list. Only the chosen one if they are not.
    pub fn tree_picked(&self, rows: &[Row]) -> Vec<usize> {
        let at = self.tree_at(rows);
        let Some(row) = rows.get(at) else {
            return vec![];
        };
        let from = self.nest.anchor.filter(|_| self.nest.of == self.now.track);
        let from = from.and_then(|(w, i)| rows.iter().position(|r| (r.way, r.item) == (w, i)));
        let from = from.unwrap_or(at);
        let (a, b) = (from.min(at), from.max(at));
        let own = |r: &Row| (r.way, r.item.family(), r.depth);
        let within = rows[a..=b].iter().all(|r| r.depth >= row.depth);
        let fits = own(&rows[from]) == own(row) && within;
        if !fits || row.item.family() == Family::Single {
            return vec![at];
        }
        (a..=b).filter(|&i| own(&rows[i]) == own(row)).collect()
    }
    /// Choose a device, and show the chain that it is in.
    pub(in crate::studio) fn tree_go(&mut self, way: Way, item: Item) {
        self.nest.of = self.now.track;
        self.nest.cursor = Some((way, item));
        self.nest.anchor = None;
        let chain = match item {
            Item::Cell(id) => way.then(id),
            _ => way,
        };
        if self.way() != chain {
            self.viewer.scroll = 0;
        }
        self.walk_to(chain);
        // What it is in is unfolded, so that it can be seen.
        let mut out = way;
        while let Some((around, id)) = out.out() {
            for item in [Item::Rig, Item::Cell(id)] {
                self.nest.folds.remove(&(self.now.track, around, item));
            }
            out = around;
        }
        for item in self.around(way, item) {
            self.nest.folds.insert((self.now.track, way, item), true);
        }
        if let (Item::Module(id), Some(l)) = (item, self.lane()) {
            if let Some(i) = l.sound.index_of(id) {
                self.sound_choose(i);
            }
        }
        if let Some(card) = self.chosen_card() {
            self.viewer.follow(card);
        }
        if let Item::Notes(id) = item {
            let at = self.lane().map(auto::note_ids);
            let at = at.and_then(|all| all.iter().position(|x| *x == id));
            self.midi.fx.device = at.unwrap_or(0);
        }
    }
    fn tree_fold(&mut self, row: &Row, folded: bool) {
        let key = (self.now.track, row.way, row.item);
        self.nest.folds.insert(key, !folded);
    }
    pub(super) fn tree_turn(&mut self, i: usize) {
        let rows = self.tree();
        if let Some((r, folded)) = rows.get(i).and_then(|r| Some((r, r.folded?))) {
            self.tree_fold(r, !folded);
        }
    }
    /// Up and down the rows, taking those between along if `keep`.
    pub fn tree_move(&mut self, d: i32, keep: bool) -> Result<()> {
        let rows = self.tree();
        ensure!(!rows.is_empty(), NOTHING);
        let at = self.tree_at(&rows);
        let last = rows.len() as i64 - 1;
        let to = (at as i64 + d as i64).clamp(0, last) as usize;
        let from = self.nest.anchor.filter(|_| self.nest.of == self.now.track);
        let from = from.unwrap_or((rows[at].way, rows[at].item));
        self.tree_go(rows[to].way, rows[to].item);
        self.nest.anchor = keep.then_some(from);
        self.tree_say();
        Ok(())
    }
    /// The end of the way is no mistake, but worth a word.
    fn stay(&mut self, why: &str) -> Result<()> {
        self.status = why.into();
        Ok(())
    }
    /// To the container around, or fold what is inside.
    pub fn tree_out(&mut self) -> Result<()> {
        let rows = self.tree();
        let at = self.tree_at(&rows);
        let Some(row) = rows.get(at) else {
            return self.stay(NOTHING);
        };
        if row.folded == Some(false) {
            self.tree_fold(row, true);
            self.status = format!("{} folded", row.name);
            return Ok(());
        }
        self.tree_up()
    }
    /// To the container around.
    pub fn tree_up(&mut self) -> Result<()> {
        let rows = self.tree();
        let at = self.tree_at(&rows);
        let Some(row) = rows.get(at) else {
            return self.stay(NOTHING);
        };
        let around = rows[..at].iter().rposition(|r| r.depth < row.depth);
        let Some(to) = around else {
            return self.stay("This is the outermost chain");
        };
        self.tree_go(rows[to].way, rows[to].item);
        self.tree_say();
        Ok(())
    }
    /// To the first thing inside, unfolding it first.
    pub fn tree_in(&mut self) -> Result<()> {
        let rows = self.tree();
        let at = self.tree_at(&rows);
        let Some(row) = rows.get(at) else {
            return self.stay(NOTHING);
        };
        let Some(folded) = row.folded else {
            return self.stay("Only a container has something inside");
        };
        if folded {
            self.tree_fold(row, false);
            self.status = format!("{} unfolded", row.name);
            return Ok(());
        }
        let next = rows.get(at + 1).filter(|r| r.depth > row.depth);
        let Some(next) = next else {
            return self.stay("Nothing is inside yet. Alt+Shift+Insert puts something there");
        };
        self.tree_go(next.way, next.item);
        self.tree_say();
        Ok(())
    }
    /// To the next chain beside the one that the chosen device is in.
    pub fn tree_beside(&mut self, d: i32) -> Result<()> {
        let rows = self.tree();
        let at = self.tree_at(&rows);
        let is_chain = |r: &Row| match r.item {
            Item::Cell(_) | Item::Chain(..) => true,
            Item::Module(id) | Item::Notes(id) => self.is_layer(r.way, r.item, id),
            _ => false,
        };
        let Some(own) = rows.get(at).map(|r| r.depth + 1) else {
            return self.stay(NOTHING);
        };
        let mut depth = own;
        let chain = (0..=at).rev().find(|&i| {
            let inner = rows[i].depth < depth;
            if inner {
                depth = rows[i].depth;
            }
            inner && is_chain(&rows[i])
        });
        let Some(chain) = chain else {
            return self.stay("There is no chain beside this one");
        };
        let depth = rows[chain].depth;
        // Those with the same container around them.
        let first = rows[..chain].iter().rposition(|r| r.depth < depth);
        let first = first.map_or(0, |i| i + 1);
        let end = rows[chain..].iter().position(|r| r.depth < depth);
        let end = end.map_or(rows.len(), |i| chain + i);
        let all: Vec<usize> = (first..end).filter(|&i| rows[i].depth == depth).collect();
        let now = all.iter().position(|i| *i == chain).unwrap_or(0);
        let next = all[(now as i64 + d as i64).rem_euclid(all.len() as i64) as usize];
        self.tree_go(rows[next].way, rows[next].item);
        self.tree_say();
        Ok(())
    }
    /// Whether a device is a layer of a container.
    pub(super) fn is_layer(&self, way: Way, item: Item, id: u16) -> bool {
        let t = self.now.session.tracks.get(self.now.track);
        let Some(l) = t.and_then(|t| t.lane.within(way.path())) else {
            return false;
        };
        match item {
            Item::Module(_) => {
                let m = l.sound.index_of(id).and_then(|i| l.sound.module(i));
                m.is_some_and(|m| m.kind == sound::Kind::Layer)
            }
            Item::Notes(_) => {
                let at = auto::note_ids(l).iter().position(|x| *x == id);
                let d = at.and_then(|at| l.sequence.as_ref()?.fx.get(at));
                d.is_some_and(|d| d.kind == notefx::Kind::Layer)
            }
            _ => false,
        }
    }
    pub(super) fn tree_say(&mut self) {
        let rows = self.tree();
        let picked = self.tree_picked(&rows);
        let at = self.tree_at(&rows);
        let Some(r) = rows.get(at) else { return };
        if picked.len() > 1 {
            self.status = format!("{} devices chosen", picked.len());
            return;
        }
        let mut path: Vec<&str> = vec![];
        let mut depth = r.depth;
        for r in rows[..at].iter().rev() {
            if r.depth < depth {
                path.push(&r.name);
                depth = r.depth;
            }
        }
        path.reverse();
        path.push(&r.name);
        let state = match r {
            r if r.off => "   •   deactivated",
            r if r.rests => "   •   deactivated with what it is in",
            r if r.on => "",
            _ => "   •   off",
        };
        self.status = path.join(" \u{203a} ") + state;
    }
}
/// Positions of the note effects of a chain by their identities.
pub(in crate::studio) fn note_at(l: &Lane, id: u16) -> Option<usize> {
    auto::note_ids(l).iter().position(|x| *x == id)
}
pub(super) use notes::locate;
