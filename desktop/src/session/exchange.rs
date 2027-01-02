// SPDX-License-Identifier: GPL-3.0-or-later
//! A plug-in in its other format, in the place of the one that is there.
//!
//! A project keeps the format that it was made with, whatever is preferred, and
//! nothing is exchanged unasked: what one format saves means nothing to the
//! other. Somebody who asks for it gets what both of them can say, which is
//! every parameter of the same name, with all that moves it.
use super::{
    hosted::{Seat, Spot},
    *,
};
use crate::audio::{
    automation::{Owner, Param},
    plugins::{self, Plugin},
};
use control::Goal;

/// The parameters of two plug-ins that are called the same. Of several with one
/// name the first goes with the first, and so on.
pub(super) fn pairs(old: &Plugin, new: &Plugin) -> Vec<(u32, u32)> {
    let plain = |s: &str| s.trim().to_lowercase();
    let mut taken = vec![false; new.params().len()];
    let mut out = vec![];
    for a in old.params() {
        let same = |b: &plugins::Param| {
            a.bypass == b.bypass && (a.bypass || plain(&a.name) == plain(&b.name))
        };
        let mut all = new.params().iter().enumerate();
        if let Some((i, b)) = all.find(|(i, b)| !taken[*i] && same(b)) {
            taken[i] = true;
            out.push((a.id, b.id));
        }
    }
    out
}
/// Which parameter of the plug-in in a seat an address names, seen from the
/// chain that it is in.
fn named(p: &Param, spot: Spot) -> Option<u32> {
    match (p, spot) {
        (Param::Plugin { id, .. }, Spot::Own) => Some(*id),
        (Param::Hosted { module, id }, Spot::Module(m)) if *module == m => Some(*id),
        (Param::Player { at, id }, Spot::Player(n)) if usize::from(*at) == n => Some(*id),
        _ => None,
    }
}

#[allow(dead_code)] // Classic has no page to ask for it.
impl Session {
    /// Put `new` in the place of the plug-in in this seat. It takes over what
    /// has the same name, what the side inputs listen to, and all that is
    /// around it. Returns the names of parameters that moved and have no
    /// counterpart, whose curves, routes and controllers are gone.
    pub fn exchange_plugin(&mut self, seat: Seat, mut new: Plugin) -> Result<Vec<String>> {
        const GONE: &str = "This plug-in is gone";
        let old = self.plugin(seat).context(GONE)?.clone();
        ensure!(
            old.instrument() == new.instrument(),
            "Only one of the two is an instrument"
        );
        let pairs = pairs(&old, &new);
        for (from, to) in &pairs {
            let a = old.params().iter().find(|x| x.id == *from);
            let b = new.params().iter().find(|x| x.id == *to);
            let Some((a, b)) = a.zip(b) else { continue };
            let share = match a.max > a.min {
                true => (a.value - a.min) / (a.max - a.min),
                false => 0.,
            };
            let mut value = b.min + share * (b.max - b.min);
            if b.steps > 0 {
                let step = (b.max - b.min) / f64::from(b.steps);
                value = b.min + ((value - b.min) / step).round() * step;
            }
            new.set(*to, value)?;
        }
        new.follow(&old);
        let id = new.id().to_string();
        let lost = std::cell::RefCell::new(vec![]);
        let turn = |p: &Param| -> Option<Param> {
            let Some(was) = named(p, seat.spot) else {
                return Some(p.clone());
            };
            let Some((_, to)) = pairs.iter().find(|x| x.0 == was) else {
                let name = old.params().iter().find(|x| x.id == was);
                let name = name.map_or(format!("Parameter {was}"), |x| x.name.clone());
                let mut lost = lost.borrow_mut();
                if !lost.contains(&name) {
                    lost.push(name);
                }
                return None;
            };
            let mut p = p.clone();
            match &mut p {
                Param::Plugin { plugin, id: at } => (*plugin, *at) = (id.clone(), *to),
                Param::Hosted { id: at, .. } | Param::Player { id: at, .. } => *at = *to,
                _ => {}
            }
            Some(p)
        };
        new.remotes = old.remotes.clone();
        for slot in new.remotes.0.iter_mut().flat_map(|p| &mut p.slots) {
            if let Some(s) = slot {
                match s.param.through(turn) {
                    Some(p) => s.param = p,
                    None => *slot = None,
                }
            }
        }
        self.readdress_at((seat.owner, seat.way), &turn)?;
        *self.plugin_mut(seat).context(GONE)? = new;
        Ok(lost.into_inner())
    }
    /// Have everything that names a setting of one chain find it under another
    /// address: curves of every sort, routes, controllers and the pages of
    /// remote controls. What `turn` has no answer for is forgotten. It is asked
    /// with addresses as they are in that chain.
    pub(in crate::session) fn readdress_at(
        &mut self,
        (owner, way): (Owner, rig::Way),
        turn: &dyn Fn(&Param) -> Option<Param>,
    ) -> Result<()> {
        const GONE: &str = "This device is gone";
        // The same by the whole address, as it is kept outside of the chain.
        let outer = |p: &Param| {
            p.through(|p| match p.past(way) {
                Some(inner) => turn(&inner).map(|n| n.under(way)),
                None => Some(p.clone()),
            })
        };
        let change = |p: &mut Param| outer(p).map(|n| *p = n).is_some();
        let owner = owner.host();
        match owner {
            Owner::Slot(..) => bail!(GONE),
            Owner::Track(i) | Owner::Clip(i, _) => {
                let t = self.tracks.get_mut(i).context(GONE)?;
                // Every chain on the way has modulators and curves of its own.
                t.rename(way, turn)?;
            }
            Owner::Bus(id) => {
                let at = self.routing.index(id).context(GONE)?;
                let b = &mut self.routing.buses[at];
                b.curves.retain_mut(|c| change(&mut c.param));
                let swept = launcher::sweeps::lists(&mut b.sweeps);
                swept.for_each(|all| all.retain_mut(|c| change(&mut c.param)));
                for m in &mut b.modulation.list {
                    m.routes.retain_mut(|r| change(&mut r.to));
                }
                let known = self.strands.buses.iter().any(|b| b.0 == id);
                if known {
                    self.with_shelf(owner, |l| l.rename_lanes(change));
                }
            }
        }
        let track = match owner {
            Owner::Track(i) | Owner::Clip(i, _) => self.tracks[i].lane.routing.id,
            Owner::Bus(_) | Owner::Slot(..) => 0,
        };
        self.mappings.retain_mut(|m| match (&mut m.to, owner) {
            (Goal::Track(t, p), Owner::Track(_)) if *t == track && track != 0 => change(p),
            (Goal::Bus(b, p), Owner::Bus(id)) if *b == id => change(p),
            _ => true,
        });
        self.repage(owner, &outer);
        Ok(())
    }
}
