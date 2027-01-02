// SPDX-License-Identifier: GPL-3.0-or-later
//! Modulators of any device by its place, for controllers. They need no page
//! on show and leave the one that is chosen there alone.
use super::*;

impl Studio {
    /// The modulators of a device, in order, with what each is called.
    pub(in crate::studio) fn movers(
        &self,
        (owner, way): (Owner, Path),
        home: Home,
    ) -> Vec<(&Modulator, String)> {
        let Some(all) = model::all_in(&self.now.session, owner, way) else {
            return vec![];
        };
        // A device that never had any may have no identity yet.
        let mine = all.of(home).filter(|_| home != Home::Notes(0));
        mine.map(|m| (m, all.title(m.id))).collect()
    }
    pub(in crate::studio) fn mover_change<T>(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        self.sway_ready(false)?;
        ensure!(!self.holding(), "Let go of the pointer first");
        self.release()?;
        self.finish_write();
        let base = self.now.clone();
        match edit(&mut self.now.session) {
            Ok(out) => {
                self.saying = Some(label.into());
                self.commit(base);
                self.saying = None;
                self.rebuild()?;
                self.status = said!("{label}   •   Ctrl+Z to undo", label = known(label));
                Ok(out)
            }
            Err(e) => {
                self.now = base;
                Err(e)
            }
        }
    }
    /// Add one of this kind to a device, the way the page does.
    pub(in crate::studio) fn mover_add(
        &mut self,
        (owner, way): (Owner, Path),
        home: Home,
        kind: Kind,
    ) -> Result<()> {
        let homes = model::homes_in(&self.now.session, owner, way);
        let at = homes.iter().position(|h| h.0 == home);
        let at = at.context("This device takes no modulators")?;
        let mine = self.fresh_modulator(kind);
        self.mover_change(&told!("Add {kind}", kind = kind.name()), |s| {
            model::settle_in(s, owner, way, home);
            // Its identity may have been given just now.
            let homes = model::homes_in(s, owner, way);
            let home = homes.get(at).context("Choose a device")?.0;
            let all = model::all_mut_in(s, owner, way).context("Choose a track")?;
            let mut new = Modulator::new(kind, home);
            if let Some(m) = mine {
                (new.params, new.port) = (m.params, m.port);
            }
            let id = all.add(new)?;
            if kind == Kind::Voicing {
                later::steer(s, owner, way, id)?;
            }
            Ok(())
        })
    }
    pub(in crate::studio) fn mover_remove(
        &mut self,
        (owner, way): (Owner, Path),
        id: u16,
    ) -> Result<()> {
        self.mover_change("Remove modulator", |s| {
            let all = model::all_mut_in(s, owner, way).context(NONE)?;
            all.remove(id).map(drop).context(NONE)
        })
    }
    pub(in crate::studio) fn mover_turn(
        &mut self,
        (owner, way): (Owner, Path),
        id: u16,
        on: bool,
    ) -> Result<()> {
        let label = if on { "Modulator on" } else { "Modulator off" };
        self.mover_change(label, |s| {
            let all = model::all_mut_in(s, owner, way).context(NONE)?;
            all.get_mut(id).context(NONE)?.on = on;
            Ok(())
        })
    }
    /// Let one move a setting of its track by an amount from -1 to 1. The
    /// setting is named from the track, wherever the modulator is.
    pub(in crate::studio) fn mover_assign(
        &mut self,
        (owner, way): (Owner, Path),
        id: u16,
        to: &Param,
        amount: f32,
    ) -> Result<()> {
        let inner = to
            .past(way)
            .context("A modulator in a chain moves what is in that chain")?;
        let inner = inner.clone();
        self.mover_change("Assign modulator", |s| {
            let amount = (amount * 1000.).round() / 1000.;
            model::assign_in(s, owner, way, id, 0, &inner, amount).map(drop)
        })
    }
    pub(in crate::studio) fn mover_release(
        &mut self,
        (owner, way): (Owner, Path),
        id: u16,
        route: u16,
    ) -> Result<()> {
        self.mover_change("Take away assignment", |s| {
            let all = model::all_mut_in(s, owner, way).context(NONE)?;
            ensure!(all.disconnect(id, route), "This assignment is gone");
            Ok(())
        })
    }
}
