// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures of the devices on a strip, and devices that go from one strip
//! to another. A picture shows what the page of the device shows, or how far a
//! dynamics device has turned the sound down. What reports nothing has its name
//! alone.
use super::{
    super::{
        mixer::{Insert, Slot, Strip},
        nest::tree::Item,
        *,
    },
    pool,
};
use crate::{
    audio::{
        automation::Owner, instruments::Kind as Sort, routing::Place as Whose,
        sound::nest::Spot as Place,
    },
    session::{
        rig::{across::Rack, Way},
        Lane as Channel,
    },
};
use mixer::{Lane, Spot};

/// What there is to draw of an insert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pic {
    /// A sound device, by its chain and address.
    Module(Way, u16),
    /// How notes begin and end on the instrument of a chain.
    Notes(Way),
}
/// Behind all inserts of a strip.
pub const END: u16 = u16::MAX;
const ONLY: &str = "Only sound devices go to another strip. Copy others on the Devices tab";
const NONE: &str = "Select a sound device first";

/// An instrument that has one loudness curve for its notes.
fn sings(l: &Channel) -> bool {
    match l.sequence.as_ref() {
        Some(q) => match &q.patch {
            Some(p) => p.kind == Sort::Parts || p.kind.layout().find("amp_env.attack").is_some(),
            None => q.sample.is_none(),
        },
        None => false,
    }
}

impl Studio {
    /// Whose devices a strip has.
    fn strip_rack(&self, lane: Lane) -> Option<(Owner, Whose)> {
        Some(match lane {
            Lane::Track(i) | Lane::Layer(i, _) => (Owner::Track(i), Whose::Track(i)),
            Lane::Folder(_, id) | Lane::Bus(id) if id != 0 => (
                Owner::Bus(id),
                Whose::Bus(self.now.session.routing.index(id)?),
            ),
            _ => return None,
        })
    }
    fn strip_patch(&self, lane: Lane, way: Way) -> Option<&crate::audio::sound::Patch> {
        let s = &self.now.session;
        match lane {
            Lane::Track(i) | Lane::Layer(i, _) => {
                Some(&s.tracks.get(i)?.lane.within(way.path())?.sound)
            }
            Lane::Folder(_, id) | Lane::Bus(id) => Some(&s.routing.bus(id)?.effects),
            Lane::Stem(_) | Lane::Pad(..) => None,
        }
    }
    /// The chain and the address of an insert that is a sound device.
    pub(in crate::studio) fn insert_device(&self, lane: Lane, slot: Slot) -> Option<(Way, u16)> {
        match slot {
            Slot::Module(k) => {
                let m = self.strip_patch(lane, Way::default())?.modules.get(k)?;
                Some((Way::default(), m.id))
            }
            Slot::Nested(way, Item::Module(id)) => Some((way, id)),
            _ => None,
        }
    }
    /// Say what there is to draw of each insert. An instrument gets a row of its
    /// own for that.
    pub(in crate::studio) fn strips_pictured(&self, strips: &mut [Strip]) {
        if !self.layout.strips.pictures {
            return;
        }
        for x in strips {
            if let Lane::Track(i) = x.lane {
                let l = &self.now.session.tracks[i].lane;
                let plugin = l.plugin.as_ref().is_some_and(|p| p.instrument());
                if let (Some(q), true) = (&l.sequence, l.rig.is_none() && !plugin) {
                    let name = match &q.patch {
                        Some(p) => p.kind.name().into(),
                        None if q.sample.is_some() => "Sampler".into(),
                        None => format!("{:?}", q.instrument),
                    };
                    let ahead = |s: &Insert| !matches!(s.slot, Slot::Player(_));
                    let at = x.inserts.iter().position(ahead).unwrap_or(x.inserts.len());
                    let new = Insert {
                        slot: Slot::Nested(Way::default(), Item::Instrument),
                        name,
                        on: true,
                        off: l.rest.instrument,
                        depth: 0,
                        pic: None,
                        key: String::new(),
                    };
                    x.inserts.insert(at, new);
                }
            }
            let lane = x.lane;
            for k in &mut x.inserts {
                k.pic = match k.slot {
                    Slot::Nested(way, Item::Instrument) => {
                        let Some(i) = lane.track() else { continue };
                        let l = self.now.session.tracks[i].lane.within(way.path());
                        l.filter(|l| sings(l)).map(|_| Pic::Notes(way))
                    }
                    slot => self.insert_device(lane, slot).and_then(|(way, id)| {
                        let p = self.strip_patch(lane, way)?;
                        let m = p.module(p.index_of(id)?)?;
                        // What holds others has them listed below it.
                        (!m.contains()).then_some(Pic::Module(way, id))
                    }),
                };
            }
        }
    }
    /// The device of a picture on a strip, for the engine.
    pub fn strip_device(&self, n: usize, pic: Pic) -> Option<pool::Which> {
        let Pic::Module(way, id) = pic else {
            return None;
        };
        let (_, place) = self.strip_rack(self.mixer.strips.get(n)?.lane)?;
        Some((place, way, id))
    }
    /// The settings of the notes on one, as (patch, attack, release) in seconds.
    pub fn strip_channel(&self, n: usize, way: Way) -> Option<&Channel> {
        match self.mixer.strips.get(n)?.lane {
            Lane::Track(i) | Lane::Layer(i, _) => {
                self.now.session.tracks.get(i)?.lane.within(way.path())
            }
            _ => None,
        }
    }
    /// Devices whose pictures were drawn last.
    pub(super) fn strips_seen(&self) -> Vec<pool::Which> {
        let pic = |h: &Hit| match h.action {
            Action::Strip(mixer::Part::Insert(n, k)) => {
                let n = usize::from(n);
                let x = self.mixer.strips.get(n)?.inserts.get(usize::from(k))?;
                self.strip_device(n, x.pic?)
            }
            _ => None,
        };
        self.hits.iter().filter_map(pic).collect()
    }
    pub fn strips_pictures(&mut self) -> Result<()> {
        let look = &mut self.layout.strips;
        look.pictures = !look.pictures;
        let on = look.pictures;
        // They have no room beside tall meters.
        look.tall &= !on;
        self.mixer_refresh();
        self.status = match on {
            true => {
                "Pictures of the devices   •   Click opens one, drag moves it, also to other strips"
            }
            false => "The strips show the names of their devices",
        }
        .into();
        Ok(())
    }

    // --------------------------------------------------------------- to other strips

    /// The strip at this place from left to right.
    pub(in crate::studio) fn strip_below(&self, x: f32) -> Option<u16> {
        self.hits.iter().find_map(|h| match h.action {
            Action::Strip(mixer::Part::Select(m)) => (x >= h.x && x < h.x + h.w).then_some(m),
            _ => None,
        })
    }
    /// Where an insert would go on another strip, if it can.
    pub(in crate::studio) fn insert_goal(
        &self,
        (n, k): (u16, u16),
        m: u16,
        (x, y): (f32, f32),
    ) -> Option<(u16, u16)> {
        let from = self.mixer.strips.get(usize::from(n))?;
        self.insert_device(from.lane, from.inserts.get(usize::from(k))?.slot)?;
        self.strip_rack(self.mixer.strips.get(usize::from(m))?.lane)?;
        let over = self.hits.iter().find_map(|h| match h.action {
            Action::Strip(mixer::Part::Insert(s, to)) if s == m => {
                let there = x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h;
                there.then_some(to)
            }
            _ => None,
        });
        Some((m, over.unwrap_or(END)))
    }
    /// Take a device to another strip, ahead of what stands there.
    pub(in crate::studio) fn insert_across(
        &mut self,
        (n, k): (u16, u16),
        (m, to): (u16, u16),
    ) -> Result<()> {
        let strip = |n: u16| self.mixer.strips.get(usize::from(n));
        let from = strip(n).context("This strip is gone")?;
        let slot = from.inserts.get(usize::from(k)).context(NONE)?;
        let name = slot.name.clone();
        let (way, id) = self.insert_device(from.lane, slot.slot).context(ONLY)?;
        let goal = strip(m).context("This strip is gone")?;
        let word = "This strip has no place for devices";
        let (a, _) = self.strip_rack(from.lane).context(word)?;
        let (b, _) = self.strip_rack(goal.lane).context(word)?;
        let slot = goal.inserts.get(usize::from(to)).map(|i| i.slot);
        let (there, at) = self.insert_spot(goal.lane, slot);
        let (from, to): (Rack, Rack) = ((a, way), (b, there));
        let label = format!("Move {name}");
        let (new, lost) = self.arrange_change(&label, |s| s.carry_across(from, id, to, at))?;
        if lost > 0 {
            self.status = format!(
                "{label}   •   {} could not follow",
                arrange::count(lost, "route or curve")
            );
        }
        self.mixer_select(usize::from(m))?;
        self.mixer_refresh();
        let strip = &self.mixer.strips[usize::from(m)];
        let mine = |i: &Insert| self.insert_device(strip.lane, i.slot) == Some((there, new));
        if let Some(k) = strip.inserts.iter().position(mine) {
            self.mixer.spot = Spot::Insert(k);
        }
        Ok(())
    }
    /// The place right ahead of an insert, or behind all.
    fn insert_spot(&self, lane: Lane, slot: Option<Slot>) -> (Way, Place) {
        let first = lane.way();
        let last = self.strip_patch(lane, first).map_or(0, |p| p.modules.len());
        let outer = |at| (first, Place { home: None, at });
        match slot {
            None | Some(Slot::Device(_)) => outer(last),
            Some(Slot::Module(k)) => outer(k),
            Some(Slot::Nested(way, Item::Module(id))) => {
                let p = self.strip_patch(lane, way);
                let spot = p.and_then(|p| p.spot(p.index_of(id)?));
                spot.map_or(outer(last), |s| (way, s))
            }
            Some(Slot::Nested(way, Item::Chain(id, n))) => {
                let home = Some((id, n));
                let p = self.strip_patch(lane, way);
                let at = p.and_then(|p| p.chain(home)).map_or(0, |c| c.len());
                (way, Place { home, at })
            }
            Some(_) => outer(0),
        }
    }
    /// Where a sound device would go on a strip: ahead of the insert at this
    /// place, or behind all.
    pub(in crate::studio) fn strip_spot(&self, m: u16, at: (f32, f32)) -> Option<(Owner, Way, Place)> {
        let strip = self.mixer.strips.get(usize::from(m))?;
        let (owner, _) = self.strip_rack(strip.lane)?;
        let over = self.hits.iter().find_map(|h| match h.action {
            Action::Strip(mixer::Part::Insert(s, k)) if s == m => {
                let inside = at.0 >= h.x && at.0 < h.x + h.w && at.1 >= h.y && at.1 < h.y + h.h;
                inside.then_some(k)
            }
            _ => None,
        });
        let slot = over.and_then(|k| strip.inserts.get(usize::from(k))).map(|i| i.slot);
        let (way, spot) = self.insert_spot(strip.lane, slot);
        Some((owner, way, spot))
    }
    /// The insert with the focus goes to the next strip that can have it.
    pub fn insert_aside(&mut self, d: i32) -> Result<()> {
        let n = self.mixer.at;
        let Spot::Insert(k) = self.mixer.spot else {
            anyhow::bail!(NONE);
        };
        let all = self.mixer.count();
        let at = self.mixer.place(n).context(NONE)?;
        let mut to = at as i32 + d;
        let goal = loop {
            ensure!(
                (0..all as i32).contains(&to),
                "There is no further strip for it"
            );
            let m = self.mixer.strip_at(to as usize);
            if self.strip_rack(self.mixer.strips[m].lane).is_some() {
                break m;
            }
            to += d;
        };
        self.insert_across((n as u16, k as u16), (goal as u16, END))?;
        self.mixer_reveal();
        Ok(())
    }
    pub fn insert_refusal(&self) -> Option<&'static str> {
        let device = || {
            let Spot::Insert(k) = self.mixer.spot else {
                return None;
            };
            let s = self.mixer.strips.get(self.mixer.at)?;
            self.insert_device(s.lane, s.inserts.get(k)?.slot)
        };
        device().is_none().then_some(NONE)
    }
    /// Move an insert of a track where one of the two is inside of others, as
    /// the list of devices does it.
    pub(in crate::studio) fn nested_carry(
        &mut self,
        track: usize,
        a: Slot,
        b: Slot,
        behind: bool,
    ) -> Result<()> {
        self.now.track = track;
        let of = |slot: Slot| match slot {
            Slot::Nested(way, item) => Some((way, item)),
            Slot::Module(_) => {
                let (way, id) = self.insert_device(Lane::Track(track), slot)?;
                Some((way, Item::Module(id)))
            }
            Slot::Player(i) => Some((Way::default(), Item::Player(i))),
            Slot::Device(i) => Some((Way::default(), Item::Insert(i))),
            Slot::Plugin => Some((Way::default(), Item::Plugin)),
            Slot::Patch => Some((Way::default(), Item::Patch)),
        };
        let rows = self.tree_whole(track);
        let row = |slot: Slot| {
            let mine = of(slot)?;
            rows.iter().find(|r| (r.way, r.item) == mine).cloned()
        };
        let (own, over) = (row(a), row(b));
        let (own, over) = own.zip(over).context("This insert is gone")?;
        let to = self.nest_near(own.item.family(), &over, behind);
        self.nest_carry(vec![own], to.context("It does not fit there")?)
    }
}
