// SPDX-License-Identifier: GPL-3.0-or-later
//! A sound device from a chain of one track or bus to a chain of another. What
//! was set for it goes along: the curves of its settings with their lanes and
//! automation clips, the modulators that live on it, copies of those beside it
//! that move it, its pages of remote controls, and controllers mapped to it.
use super::{
    moves::{addresses, module, note, Berth, Names, GONE, LAYER},
    parcel::Parcel,
    *,
};
use crate::audio::{
    automation::{Owner, MAX_CURVES},
    modulation::{Home, Modulators},
    sound::{nest::Spot, Patch},
};
use crate::session::control::{Goal, Whose};

/// Whose sound devices, and in which of its chains.
pub type Rack = (Owner, Way);

impl Session {
    fn rack_mut(&mut self, (owner, way): Rack) -> Result<(&mut Patch, &mut Modulators)> {
        match owner {
            Owner::Track(i) => {
                let t = self.tracks.get_mut(i).context("This track is gone")?;
                let l = t.lane.within_mut(way.path()).context(LAYER)?;
                Ok((&mut l.sound, &mut l.modulation))
            }
            Owner::Bus(id) => {
                let b = self.routing.buses.iter_mut().find(|b| b.id == id);
                let b = b.filter(|_| way.path().is_empty());
                let b = b.context("This strip has no place for devices")?;
                Ok((&mut b.effects, &mut b.modulation))
            }
            Owner::Clip(..) | Owner::Slot(..) => bail!("Devices are on tracks and buses"),
        }
    }
    /// Who pages and mappings say it is.
    fn whose(&mut self, owner: Owner) -> Result<Whose> {
        Ok(match owner {
            Owner::Track(i) => Whose::Track(self.track_id(i)?),
            Owner::Bus(id) => Whose::Bus(id),
            Owner::Clip(..) | Owner::Slot(..) => bail!("Devices are on tracks and buses"),
        })
    }
    /// Where the sheet of an older sound moves this device, modulators take its
    /// place first, as they can go along or be told.
    pub fn free_of_sheet(&mut self, from: Rack, id: u16) -> Result<()> {
        let (sound, _) = self.rack_mut(from)?;
        let mut own = vec![];
        if let Some(m) = sound.index_of(id).and_then(|i| sound.module(i)) {
            addresses(m, &mut own);
        }
        if sound.routes.iter().any(|r| own.contains(&r.module)) {
            older::arrived(self, from.0);
        }
        Ok(())
    }
    /// Take a device there. Returns its address and how many routes and curves
    /// could not follow: those of modulators further out, and those that clips
    /// carry. After an error the project is half done, so work on a copy.
    pub fn carry_across(
        &mut self,
        from: Rack,
        id: u16,
        to: Rack,
        at: Spot,
    ) -> Result<(u16, usize)> {
        ensure!(from.0 != to.0, "Both places are on the same strip");
        self.free_of_sheet(from, id)?;
        let (sound, movers) = self.rack_mut(from)?;
        let i = sound.index_of(id).context(GONE)?;
        let m = sound.module(i).context(GONE)?;
        let mut old = vec![];
        addresses(m, &mut old);
        ensure!(
            !sound.routes.iter().any(|r| old.contains(&r.module)),
            "A rack modulator of its sound moves this device. Clear that route first"
        );
        let parcel = Parcel::of_modules(sound, movers, &[id])?;
        let mut lost = parcel.left.len();
        sound.remove(i);
        sound.remotes.0.retain(|p| !old.contains(&p.module));
        let living = |m: &crate::audio::modulation::Modulator| {
            matches!(m.home, Home::Module(id) if old.contains(&id)).then_some(m.id)
        };
        let living: Vec<u16> = movers.list.iter().filter_map(living).collect();
        for id in living {
            movers.remove(id);
        }

        let (sound, movers) = self.rack_mut(to)?;
        let (there, _) = parcel.put_sound(sound, movers, at)?;
        let new = sound.index_of(there).and_then(|i| sound.module(i));
        let mut fresh = vec![];
        addresses(new.context(GONE)?, &mut fresh);
        let names: Names = old.into_iter().zip(fresh).collect();

        lost += self.follow_across(from, to, &|p| module(p, &names))?;
        Ok((there, lost))
    }
    /// The same for a note effect, from track to track. The other track needs
    /// notes of its own by then.
    pub fn carry_note_across(
        &mut self,
        from: (usize, Way),
        id: u16,
        to: (usize, Way),
        at: Berth,
    ) -> Result<(u16, usize)> {
        ensure!(from.0 != to.0, "Both places are on the same track");
        let t = self.tracks.get_mut(from.0).context("This track is gone")?;
        let l = t.lane.within_mut(from.1.path()).context(LAYER)?;
        automation::settle_notes(l);
        let parcel = Parcel::of_notes(l, &[id])?;
        let mut lost = parcel.left.len();
        let ids = |d: &notefx::Device| {
            let one = notefx::Chain(vec![d.clone()]);
            one.all().iter().map(|d| d.id).collect::<Vec<_>>()
        };
        let old = ids(parcel.notes.first().context(GONE)?);
        let fx = &mut l.sequence.as_mut().context(GONE)?.fx;
        let place = fx.place(id).context(GONE)?;
        let (list, i) = notefx::nest::locate(&mut fx.0, place).context(GONE)?;
        list.remove(i);
        automation::settle_notes(l);
        let living = |m: &crate::audio::modulation::Modulator| {
            matches!(m.home, Home::Notes(id) if old.contains(&id)).then_some(m.id)
        };
        let living: Vec<u16> = l.modulation.list.iter().filter_map(living).collect();
        for id in living {
            l.modulation.remove(id);
        }

        let t = self.tracks.get_mut(to.0).context("This track is gone")?;
        let there = t.put_notes(to.1, at, &parcel)?;
        let l = t.lane.within(to.1.path()).context(LAYER)?;
        let fx = &l.sequence.as_ref().context(GONE)?.fx;
        let new = fx.place(there).and_then(|i| fx.get(i)).context(GONE)?;
        let names: Names = old.into_iter().zip(ids(new)).collect();
        let (from, to) = ((Owner::Track(from.0), from.1), (Owner::Track(to.0), to.1));
        lost += self.follow_across(from, to, &|p| note(p, &names))?;
        Ok((there, lost))
    }
    /// Put copies of sound devices there. Returns the address of the first one
    /// and how many routes could not come along.
    pub fn put_across(&mut self, p: &Parcel, to: Rack, at: Spot) -> Result<(u16, usize)> {
        let (sound, movers) = self.rack_mut(to)?;
        p.put_sound(sound, movers, at)
    }
    /// Have everything that knows a device find it on another strip. `name`
    /// says what its settings are called there. Returns how many could not.
    fn follow_across(
        &mut self,
        from: Rack,
        to: Rack,
        name: &dyn Fn(&Param) -> Option<Param>,
    ) -> Result<usize> {
        let mut lost = 0;
        // What its settings are called now, for those that are its own.
        let own = |p: &Param| p.past(from.1).and_then(|p| name(&p));
        let turn = |p: &Param| p.through(|p| own(p).map(|p| p.under(to.1)));
        let mut moved = vec![];
        self.curves_of(from.0)?.retain(|c| match turn(&c.param) {
            Some(param) => {
                moved.push(Curve { param, ..c.clone() });
                false
            }
            None => true,
        });
        let list = self.curves_of(to.0)?;
        list.extend(moved);
        ensure!(
            list.len() <= MAX_CURVES,
            "A track or bus has room for {MAX_CURVES} automation curves"
        );
        let shelf = self.with_shelf(from.0, |s| {
            let mut out = crate::session::lanes::Shelf::default();
            s.rows.retain(|r| {
                let new =
                    turn(&r.param).map(|param| crate::session::lanes::Row { param, ..r.clone() });
                let gone = new.is_some();
                out.rows.extend(new);
                !gone
            });
            s.clips.retain(|c| {
                let new = turn(&c.param).map(|param| autoclips::Held { param, ..c.clone() });
                let gone = new.is_some();
                out.clips.extend(new);
                !gone
            });
            for (a, b) in [(&mut s.off, &mut out.off), (&mut s.held, &mut out.held)] {
                b.extend(a.iter().filter_map(turn));
                a.retain(|p| turn(p).is_none());
            }
            if s.cover.as_ref().is_some_and(|p| turn(p).is_some()) {
                s.cover = None;
            }
            out
        });
        self.with_shelf(to.0, |s| {
            let shelf = shelf.unwrap_or_default();
            s.rows.extend(shelf.rows);
            s.clips.extend(shelf.clips);
            s.off.extend(shelf.off);
            s.held.extend(shelf.held);
        });
        // Controllers, and pages of folders and of the project.
        let (a, b) = (self.whose(from.0)?, self.whose(to.0)?);
        let same = |g: &Goal| match (g, a) {
            (Goal::Track(t, p), Whose::Track(id)) | (Goal::Bus(t, p), Whose::Bus(id)) => {
                (*t == id).then(|| turn(p)).flatten()
            }
            _ => None,
        };
        for m in &mut self.mappings {
            if let Some(p) = same(&m.to) {
                m.to = match b {
                    Whose::Track(id) => Goal::Track(id, p),
                    Whose::Bus(id) => Goal::Bus(id, p),
                };
            }
        }
        for slot in self.far_slots().flatten().filter(|s| s.of == Some(a)) {
            if let Some(param) = turn(&slot.param) {
                (slot.of, slot.param) = (Some(b), param);
            }
        }
        // What is left behind has nothing to move any more. Those beside the
        // device came along as copies, so nothing is lost with their routes.
        let cut = |m: &mut Modulators, around: Way| {
            let count = |m: &Modulators| m.list.iter().map(|m| m.routes.len()).sum::<usize>();
            let before = count(m);
            for m in &mut m.list {
                let near = |p: &Param| p.clone().under(around);
                m.routes.retain(|r| turn(&near(&r.to)).is_none());
            }
            before - count(m)
        };
        cut(self.rack_mut(from)?.1, from.1);
        if let Owner::Track(i) = from.0 {
            let lane = &mut self.tracks[i].lane;
            let stays = |p: &Param| turn(p).is_none().then(|| p.clone());
            lost += lane.readdress(&stays);
            // Those of the layers around it say where it was from there.
            let mut around = Way::default();
            for &id in from.1.path() {
                around = around.then(id);
                let l = lane.within_mut(around.path()).context(LAYER)?;
                lost += cut(&mut l.modulation, around);
            }
        }
        Ok(lost)
    }
    fn curves_of(&mut self, owner: Owner) -> Result<&mut Vec<Curve>> {
        match owner {
            Owner::Track(i) => {
                let t = self.tracks.get_mut(i).context("This track is gone")?;
                Ok(&mut t.lane.curves)
            }
            Owner::Bus(id) => {
                let b = self.routing.buses.iter_mut().find(|b| b.id == id);
                Ok(&mut b.context("This bus is gone")?.curves)
            }
            Owner::Clip(..) | Owner::Slot(..) => bail!("Devices are on tracks and buses"),
        }
    }
}
