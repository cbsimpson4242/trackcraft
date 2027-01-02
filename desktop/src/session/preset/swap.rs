// SPDX-License-Identifier: GPL-3.0-or-later
//! Another device in the place of one, with an account of what it takes over
//! and of what has to go.
//!
//! The place, whether it is on, and the chain around it stay. A setting of the
//! new device that has the same name as one of the old and counts the same way
//! takes what named that one: curves, routes, controllers and knobs of remote
//! pages. A device as it comes from the list takes its value, too; a preset
//! brings its own. Everything else that named the old device would name nothing
//! and goes, which the account says. Made on a copy of the project, it tells
//! beforehand what would happen.
use super::{
    rack::{home_of, is_on, same_setting, Put, Rack, Which},
    Site,
};
use crate::{
    audio::{
        automation::{self as auto, Info, Owner, Param},
        modulation::Home,
        plugins::Plugin,
        sound,
    },
    session::{control::Goal, exchange, notefx, Lane, Session},
};
use anyhow::{bail, ensure, Context, Result};

const GONE: &str = "This device is gone";

/// What became of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Account {
    /// The new device, or the first of several.
    pub at: Option<Which>,
    /// Settings whose value it has from the old one, where that says anything.
    pub values: Vec<String>,
    /// What still moves the setting that it moved.
    pub kept: Vec<String>,
    /// What named something that is no longer there.
    pub lost: Vec<String>,
    /// Devices inside of the old one that are in the new one now.
    pub inside: Vec<String>,
    /// Plug-ins that are off until their file is approved.
    pub held: Vec<String>,
}
impl Account {
    fn lose(&mut self, what: String) {
        if !self.lost.contains(&what) {
            self.lost.push(what);
        }
    }
}

/// A thing that names a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    Curve,
    Event,
    Route,
    Control,
    Page,
}
impl Use {
    fn of(self, name: &str) -> String {
        match self {
            Self::Curve => format!("Automation curve of {name}"),
            Self::Event => format!("Event curves of {name}"),
            Self::Route => format!("Modulation of {name}"),
            Self::Control => format!("Controller on {name}"),
            Self::Page => format!("Remote control of {name}"),
        }
    }
}

/// Everything that names a setting of this chain or of one inside of it, with
/// addresses as they are in the chain, each once.
fn uses(s: &Session, track: usize, site: Site) -> Result<Vec<(Use, Param)>> {
    let t = s.tracks.get(track).context("Choose a track")?;
    let id = t.lane.routing.id;
    let mut out: Vec<(Use, Param)> = vec![];
    let mut note = |what: Use, p: &Param| {
        if !out.iter().any(|x| x.0 == what && x.1 == *p) {
            out.push((what, p.clone()));
        }
    };
    let all = site.way.path();
    for n in 0..=all.len() {
        let here = crate::session::rig::Way::new(&all[n..]);
        // The lists of a lane are walked by what changes them.
        let mut l = t.lane.within(&all[..n]).context(GONE)?.clone();
        let inner = |p: &Param| p.past(here).map(|p| p.into_owned());
        for c in l.curve_lists().flat_map(|all| all.iter()) {
            inner(&c.param).iter().for_each(|p| note(Use::Curve, p));
        }
        for h in &l.strands.clips {
            inner(&h.param).iter().for_each(|p| note(Use::Curve, p));
        }
        let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
        for p in routes.filter_map(|r| inner(&r.to)) {
            note(Use::Route, &p);
        }
        let carried = std::cell::RefCell::new(vec![]);
        l.rename_carried(|p| {
            carried.borrow_mut().extend(inner(p));
            true
        });
        carried.into_inner().iter().for_each(|p| note(Use::Event, p));
        l.strands.rename_slots(|p| {
            inner(p).iter().for_each(|p| note(Use::Page, p));
            true
        });
    }
    for m in &s.mappings {
        if let Goal::Track(of, p) = &m.to {
            if *of == id && id != 0 {
                p.past(site.way).iter().for_each(|p| note(Use::Control, p));
            }
        }
    }
    Ok(out)
}
/// The names of these devices and of all inside of them.
fn names_of(list: &[sound::Module]) -> Vec<String> {
    let inner = |m: &sound::Module| {
        let all: Vec<String> = m.chains.iter().flat_map(|c| names_of(c)).collect();
        let own = (m.kind != sound::Kind::Layer).then(|| m.title());
        own.into_iter().chain(all)
    };
    list.iter().flat_map(|m| inner(m).collect::<Vec<_>>()).collect()
}
fn effects_of(list: &[notefx::Device]) -> Vec<String> {
    let inner = |d: &notefx::Device| {
        let own = (d.kind != notefx::Kind::Layer).then(|| match d.name.is_empty() {
            true => d.kind.name().to_string(),
            false => d.name.clone(),
        });
        own.into_iter().chain(effects_of(d.inside()))
    };
    list.iter().flat_map(|d| inner(d).collect::<Vec<_>>()).collect()
}
/// What is in the chains of a device, without the device.
fn held_by(rack: &Rack) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for m in &rack.sound.modules {
        all.extend(m.chains.iter().flat_map(|c| names_of(c)));
    }
    for d in &rack.notes.0 {
        all.extend(effects_of(d.inside()));
    }
    if let Some((r, _)) = &rack.rig {
        let name = |c: &crate::session::rig::Cell| c.lane.name.clone();
        let names = r.cells.iter().enumerate();
        all.extend(names.map(|(i, c)| match name(c) {
            n if n.is_empty() => format!("Layer {}", i + 1),
            n => n,
        }));
    }
    all
}
fn plugin_of(r: &Rack) -> Option<&Plugin> {
    let first = r.sound.modules.first().and_then(|m| m.hosted.as_deref());
    let player = r.players.first().map(|p| &p.plugin);
    first.or(player).or(r.plugin.as_ref().map(|p| &p.0))
}
/// The address of the setting that is called the same on the new device.
fn same(p: &Param, was: &Rack, rack: &Rack) -> Option<Param> {
    let turn = |id: u32| {
        // Numbers of parameters mean something to their own plug-in only.
        let (old, new) = plugin_of(was).zip(plugin_of(rack))?;
        let pairs = exchange::pairs(old, new);
        pairs.into_iter().find(|x| x.0 == id).map(|x| x.1)
    };
    match p {
        Param::Hosted { module, id } => turn(*id).map(|id| Param::Hosted { module: *module, id }),
        Param::Player { at, id } => turn(*id).map(|id| Param::Player { at: *at, id }),
        Param::Plugin { id, .. } => {
            let plugin = plugin_of(rack)?.id().to_string();
            turn(*id).map(|id| Param::Plugin { plugin, id })
        }
        p => same_setting(p, was, rack),
    }
}
/// Whether it is a setting of the device itself, not of one inside of it.
fn own(p: &Param, home: Home) -> bool {
    match p {
        Param::Module { module, .. } | Param::Hosted { module, .. } => home == Home::Module(*module),
        Param::Notes { effect, .. } | Param::NoteNode { effect, .. } => home == Home::Notes(*effect),
        Param::Within { .. } => false,
        _ => true,
    }
}

/// Exactly one device of a sort that is exchanged where it stands.
fn lone(rack: &Rack, old: Which) -> bool {
    rack.count() == 1
        && rack.modulation.list.is_empty()
        && match old {
            Which::Module(_) => rack.sound.modules.len() == 1,
            Which::Notes(_) => rack.notes.0.len() == 1,
            _ => false,
        }
}
/// Chains of the old device for the new one, as far as they mean the same.
fn rehouse(old: &sound::Module, new: &mut sound::Module) {
    if old.kind.layered() != new.kind.layered() {
        return;
    }
    for (i, chain) in old.chains.iter().enumerate() {
        if chain.is_empty() {
            continue;
        }
        if let Some(room) = new.room(i).filter(|c| c.is_empty()) {
            *room = chain.clone();
        }
    }
}
impl Lane {
    /// The one device of this rack where the old one stands. It keeps the
    /// address, so that whatever names the devices inside of it, and what lives
    /// on it, goes on.
    fn turn_into(&mut self, old: Which, rack: &Rack) -> Result<()> {
        match old {
            Which::Module(id) => {
                let i = self.sound.index_of(id).context(GONE)?;
                let mut new = rack.sound.modules.first().context(GONE)?.clone();
                let was = self.sound.module_mut(i).context(GONE)?;
                ensure!(
                    was.kind != sound::Kind::Layer,
                    "Replace the devices in this layer, or its container"
                );
                (new.id, new.on, new.off) = (was.id, was.on, was.off);
                let hears = |m: &sound::Module| m.kind.key_setting().is_some();
                if hears(was) && hears(&new) && new.tap.is_none() {
                    new.tap = was.tap;
                }
                if new.chains.iter().all(Vec::is_empty) {
                    rehouse(was, &mut new);
                }
                *was = new;
            }
            Which::Notes(i) => {
                auto::settle_notes(self);
                let fx = &mut self.sequence.as_mut().context(GONE)?.fx;
                let mut new = rack.notes.0.first().context(GONE)?.clone();
                let was = fx.get_mut(i).context(GONE)?;
                ensure!(
                    was.kind != notefx::Kind::Layer,
                    "Replace the effects in this layer, or its container"
                );
                (new.id, new.on, new.off) = (was.id, was.on, was.off);
                let alike = was.kind.layered() == new.kind.layered();
                if alike && new.kind.holds() && new.inside().is_empty() {
                    if let Some(room) = new.inside_mut() {
                        *room = was.inside().to_vec();
                    }
                }
                new.trim();
                *was = new;
            }
            _ => bail!("This is exchanged as a whole"),
        }
        Ok(())
    }
}

impl Session {
    /// Put another device in the place of this one, see above. `plain` is for a
    /// device as it comes, which takes over the values.
    pub fn swap_device(
        &mut self,
        site: Site,
        old: Which,
        rack: &Rack,
        plain: bool,
    ) -> Result<Account> {
        let Owner::Track(track) = site.owner else {
            bail!("Choose a device of a track");
        };
        if let (Which::Notes(_), Some(t)) = (old, self.tracks.get_mut(track)) {
            // Each gets an address of its own, by which it is found again.
            auto::settle_notes(t.lane.within_mut(site.way.path()).context(GONE)?);
        }
        if let Which::Module(id) = old {
            self.free_of_sheet((site.owner, site.way), id)?;
        }
        let before = self.clone();
        let was = before.rack(site, old)?;
        let lane = |s: &Session| -> Result<Lane> {
            let t = s.tracks.get(track).context("Choose a track")?;
            Ok(t.lane.within(site.way.path()).context(GONE)?.clone())
        };
        let there = lane(&before)?;
        let home = home_of(&there, old);
        let about = |s: &Session, p: &Param| -> Option<Info> {
            auto::info(s, site.owner, &p.clone().under(site.way))
        };
        let mut out = Account::default();
        let mut used = uses(&before, track, site)?;
        used.retain(|u| is_on(u.1.base(), &there, old));

        // The device itself.
        let whole = !lone(rack, old);
        if whole {
            let done = self.put_rack(site, rack, Put::Instead { old, keep: true })?;
            (out.at, out.held) = (done.at, done.held);
            done.lost.into_iter().for_each(|x| out.lose(x));
        } else {
            let t = self.tracks.get_mut(track).context("Choose a track")?;
            let l = t.lane.within_mut(site.way.path()).context(GONE)?;
            l.turn_into(old, rack)?;
            out.at = Some(old);
        }
        let (now, at) = (lane(self)?, out.at.unwrap_or(old));

        // Where each of its settings is now.
        let all = auto::list(&before, site.owner);
        let mut all: Vec<Param> = all
            .iter()
            .filter_map(|p| Some(p.past(site.way)?.into_owned()))
            .filter(|p| is_on(p, &there, old) && own(p, home))
            .collect();
        for (_, p) in &used {
            if own(p.base(), home) && !all.contains(p.base()) {
                all.push(p.base().clone());
            }
        }
        let mut table: Vec<(Param, Param, Info, Info)> = vec![];
        // Called the same, and something else.
        let mut other: Vec<Param> = vec![];
        for p in all {
            let new = same(&p, &was, rack);
            let found = new.and_then(|n| Some((about(&before, &p)?, about(self, &n)?, n)));
            match found {
                Some((a, b, n)) if a.scale.means(&b.scale) => table.push((p, n, a, b)),
                Some((_, _, n)) if whole => other.push(n),
                _ => {}
            }
        }
        let turn = |p: &Param| -> Option<Param> {
            if let Some(t) = table.iter().find(|t| t.0 == *p) {
                return Some(t.1.clone());
            }
            if other.contains(p) {
                return None;
            }
            if whole && table.iter().any(|t| t.1 == *p) {
                // It has been renamed with the rest.
                return Some(p.clone());
            }
            let was_here = is_on(p, &there, old) || is_on(p, &now, at);
            let stands = !own(p, home) && about(self, p).is_some();
            (!was_here || stands).then(|| p.clone())
        };
        // Said in the words of the old device.
        for (what, p) in &used {
            let to = p.through(|p| turn(p));
            let name = about(&before, p).map_or("a setting".into(), |i| i.name);
            match to {
                Some(_) => out.kept.push(what.of(&name)),
                None => out.lose(what.of(&name)),
            }
        }
        let pages = match old {
            Which::Notes(i) => {
                let fx = there.sequence.as_ref().map(|q| &q.fx);
                fx.and_then(|c| c.get(i)).map(|d| d.remotes.clone())
            }
            _ => None,
        };
        // Its own pages of remote controls go by the same names.
        let pages = pages.map(|mut pages| {
            for slot in pages.0.iter_mut().flat_map(|p| &mut p.slots) {
                *slot = slot.take().and_then(|mut s| {
                    s.param = s.param.through(|p| turn(p))?;
                    Some(s)
                });
            }
            pages
        });
        let moves: Vec<(Param, Option<Param>)> = {
            let mut all: Vec<Param> = used.iter().map(|u| u.1.base().clone()).collect();
            all.extend(table.iter().map(|t| t.0.clone()));
            if whole {
                all.extend(table.iter().map(|t| t.1.clone()));
                all.extend(other.iter().cloned());
            }
            // Lanes, rules and the like name settings that have no curve.
            let shelf = &there.strands;
            let rows = shelf.rows.iter().map(|r| &r.param);
            let rest = rows.chain(&shelf.off).chain(shelf.rules.iter().map(|r| &r.0));
            all.extend(rest.map(|p| p.base().clone()));
            all.into_iter().map(|p| (turn(&p), p)).map(|(n, p)| (p, n)).collect()
        };
        let moved = |p: &Param| match moves.iter().find(|m| m.0 == *p) {
            Some(m) => m.1.clone(),
            None => Some(p.clone()),
        };
        self.readdress_at((site.owner, site.way), &moved)?;

        // Values and points in the unit of the new setting.
        for (from, to, a, b) in &table {
            let (old_at, new_at) = (from.clone().under(site.way), to.clone().under(site.way));
            if a.scale != b.scale {
                self.rescale(track, &new_at, &|x| a.scale.over_to(&b.scale, x))?;
            }
            if !plain {
                continue;
            }
            let value = auto::read(&before, site.owner, &old_at);
            let here = auto::read(self, site.owner, &new_at);
            if let Some((x, y)) = value.map(|x| a.scale.over_to(&b.scale, x)).zip(here) {
                if x != y {
                    auto::write(self, site.owner, &new_at, x)?;
                    out.values.push(b.name.clone());
                }
            }
        }
        if let (false, Which::Notes(i), Some(pages)) = (whole, old, pages) {
            let t = self.tracks.get_mut(track).context("Choose a track")?;
            let l = t.lane.within_mut(site.way.path()).context(GONE)?;
            let fx = l.sequence.as_mut().and_then(|q| q.fx.get_mut(i));
            let d = fx.context(GONE)?;
            if d.remotes.0.is_empty() {
                d.remotes = pages;
            }
        }

        // What was inside of it, and what lived there.
        let had = held_by(&was);
        let has = match out.at {
            Some(at) if !whole => held_by(&self.rack(site, at)?),
            _ => vec![],
        };
        let mut left = has.clone();
        for name in had {
            match left.iter().position(|x| *x == name) {
                Some(i) => out.inside.push(left.remove(i)),
                None => out.lost.push(format!("{name}, which is inside of it")),
            }
        }
        let l = self.tracks.get_mut(track).context("Choose a track")?;
        let l = l.lane.within_mut(site.way.path()).context(GONE)?;
        let notes = auto::note_ids(l);
        let gone: Vec<u16> = l
            .modulation
            .list
            .iter()
            .filter(|m| match m.home {
                Home::Module(id) => l.sound.index_of(id).is_none(),
                Home::Notes(id) => !notes.contains(&id),
                _ => false,
            })
            .map(|m| m.id)
            .collect();
        for id in gone {
            out.lose(format!("Modulator {}", l.modulation.title(id)));
            l.modulation.remove(id);
        }
        Ok(out)
    }
    /// Turn the points of every absolute curve of a setting.
    fn rescale(&mut self, track: usize, p: &Param, f: &dyn Fn(f32) -> f32) -> Result<()> {
        let l = &mut self.tracks.get_mut(track).context("Choose a track")?.lane;
        let turn = |points: &mut Vec<auto::Point>| {
            points.iter_mut().for_each(|x| *x = x.clone().through(f));
        };
        for c in l.curve_lists().flatten().filter(|c| c.param == *p) {
            turn(&mut c.points);
        }
        for h in l.strands.clips.iter_mut().filter(|h| h.param == *p) {
            turn(&mut h.under);
            h.blocks.iter_mut().for_each(|b| turn(&mut b.points));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "swap_tests.rs"]
mod tests;
