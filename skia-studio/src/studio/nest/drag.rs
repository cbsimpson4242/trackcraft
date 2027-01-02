// SPDX-License-Identifier: GPL-3.0-or-later
//! A card of the row on its way to another place: along the row, into or out of
//! a container, to the list beside it, to another track of the list of tracks
//! or to a strip of the mixer. With Ctrl held a copy goes there. Every place is
//! tried on a copy of the project before the pointer says that it takes the
//! device, so what refuses it there says why beforehand. The moves themselves
//! are those of the list and of the mixer.
use std::time::Instant;
use super::{
    edits::{self, Place},
    panel::Side,
    row::{self, Gap},
    tree::{Family, Item, Row},
    *,
};
use crate::{
    audio::{automation::Owner, sound::nest::Spot},
    session::rig::{Berth, Parcel},
    studio::browser::take::Target,
};

const GONE: &str = "This device is gone";
const SELF: &str = "A container does not go into itself";
const REMAINS: &str = "This stays on its track. Drag it with Ctrl held to take a copy there";
const STAYS: &str = "This stays where it is in its chain";

/// Where something would go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Land {
    Place(Place),
    /// To play the notes of a chain that has nothing to play them.
    Voice(Way),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct To {
    pub owner: Owner,
    pub land: Land,
}
/// What is marked below the pointer.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    /// A gap of the row.
    Gap(usize),
    /// The card of a container that it goes into.
    Card(usize),
    /// A row of the list.
    List(usize, Side),
    /// A track or a strip.
    Area(Hit),
}
#[derive(Clone, Debug)]
pub struct Over {
    pub mark: Mark,
    /// What the place is called.
    pub name: String,
    /// Where it goes, or why it cannot.
    pub to: Result<To, String>,
    pub copy: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rest {
    Scroll(i32),
    Tab(Tab),
    Track(usize),
}
pub struct Carry {
    /// What is carried, and the track that it is from.
    rows: Vec<Row>,
    track: usize,
    card: usize,
    from: (f32, f32),
    pub at: (f32, f32),
    pub begun: bool,
    pub over: Option<Over>,
    /// What was tried last, and what came of it.
    tried: Option<(To, bool, Option<String>)>,
    /// What the pointer waits on, and since when.
    rests: Option<(Rest, Instant)>,
    /// Another track was shown on the way.
    left: bool,
}
impl Carry {
    pub fn name(&self) -> String {
        match self.rows.as_slice() {
            [one] => one.name.clone(),
            all => arrange::count(all.len(), "device"),
        }
    }
    /// It is one of those on the way.
    pub fn has(&self, track: usize, r: &Row) -> bool {
        let same = |x: &Row| (x.way, x.item) == (r.way, r.item);
        self.begun && track == self.track && self.rows.iter().any(same)
    }
}

/// Devices of one list, as copies.
fn lift(s: &Session, track: usize, rows: &[Row]) -> Result<Parcel> {
    let t = s.tracks.get(track).context(commands::NO_TRACKS)?;
    edits::lift(t, rows)
}
impl Session {
    /// Take devices of a track somewhere, or copies of them. Returns where the
    /// first one is then, and how many routes and curves could not go along.
    /// After an error the project is half done, so work on a copy.
    pub(super) fn bear(
        &mut self,
        (track, rows): (usize, &[Row]),
        to: To,
        copy: bool,
        seed: u32,
    ) -> Result<((Way, Item), usize)> {
        let around = self.clone();
        let bpm = self.pace();
        let mut all = vec![track];
        if let Owner::Track(i) = to.owner {
            if i != track {
                all.push(i);
            }
        }
        let lent: Vec<usize> = all.iter().copied().filter(|&i| self.lend_slots(i)).collect();
        let done = match copy {
            true => self.bear_copy((track, rows), to, seed, bpm)?,
            false => self.bear_move((track, rows), to, bpm)?,
        };
        for &i in &all {
            let t = self.tracks.get_mut(i).context(commands::NO_TRACKS)?;
            t.settle_kinds();
            let fits = t.lane.rig.as_ref().is_none_or(|r| r.valid());
            ensure!(fits && t.lane.sound.valid(), "This does not fit together");
            if lent.contains(&i) {
                self.return_slots(i);
            }
            self.reprint(i, &around.tracks[i])?;
        }
        Ok(done)
    }
    fn bear_copy(
        &mut self,
        (track, rows): (usize, &[Row]),
        to: To,
        seed: u32,
        bpm: session::Bpm,
    ) -> Result<((Way, Item), usize)> {
        let new = lift(self, track, rows)?;
        let lost = new.left.len();
        let i = match (to.owner, to.land) {
            (Owner::Track(i), _) => i,
            (_, Land::Place(Place::Module(way, spot))) => {
                let (id, lost) = self.put_across(&new, (to.owner, way), spot)?;
                return Ok(((way, Item::Module(id)), lost));
            }
            _ => anyhow::bail!("A bus has no notes, so only sound devices go there"),
        };
        let t = self.tracks.get_mut(i).context(commands::NO_TRACKS)?;
        let own = match to.land {
            Land::Place(place) => {
                if new.modules.is_empty() {
                    edits::with_notes(t, bpm)?;
                }
                edits::place_parcel(t, &new, place, seed)?
            }
            Land::Voice(way) => {
                edits::with_notes(t, bpm)?;
                t.replace_instrument(way, &new)?;
                let l = t.lane.within(way.path()).context(row::LOST)?;
                let item = if l.rig.is_some() { Item::Rig } else { Item::Instrument };
                (way, item)
            }
        };
        Ok((own, lost))
    }
    fn bear_move(
        &mut self,
        (track, rows): (usize, &[Row]),
        to: To,
        bpm: session::Bpm,
    ) -> Result<((Way, Item), usize)> {
        let Land::Place(place) = to.land else {
            anyhow::bail!("An instrument stays with its notes. Hold Ctrl to take a copy there");
        };
        for r in rows {
            if let (Item::Module(id), Place::Module(way, _)) = (r.item, place) {
                if way != r.way {
                    self.free_of_sheet((Owner::Track(track), r.way), id)?;
                }
            }
        }
        if to.owner == Owner::Track(track) {
            let t = self.tracks.get_mut(track).context(commands::NO_TRACKS)?;
            let (next, lost) = edits::carry_rows(t, rows, place)?;
            return Ok((next.context(GONE)?, lost));
        }
        let (mut first, mut lost) = (None, 0);
        for (n, r) in rows.iter().enumerate() {
            let (own, gone) = match (r.item, place, to.owner) {
                (Item::Module(id), Place::Module(way, s), _) => {
                    let at = Spot { at: s.at + n, ..s };
                    let from = (Owner::Track(track), r.way);
                    let (id, gone) = self.carry_across(from, id, (to.owner, way), at)?;
                    ((way, Item::Module(id)), gone)
                }
                (Item::Notes(id), Place::Notes(way, b), Owner::Track(i)) => {
                    let t = self.tracks.get_mut(i).context(commands::NO_TRACKS)?;
                    edits::with_notes(t, bpm)?;
                    let at = Berth { at: b.at + n, ..b };
                    let (id, gone) = self.carry_note_across((track, r.way), id, (i, way), at)?;
                    ((way, Item::Notes(id)), gone)
                }
                _ => anyhow::bail!(REMAINS),
            };
            first.get_or_insert(own);
            lost += gone;
        }
        Ok((first.context(GONE)?, lost))
    }
}

impl Gap {
    /// The place for what is carried, full or not, as a device that moves
    /// within a full chain finds room in it. Else why there is none.
    fn lands(&self, item: Item) -> Result<Land, String> {
        let family = item.family();
        let all = self.places.iter().chain(&self.full);
        let here = all.copied().find(|p| p.family() == family);
        let plays = matches!(item, Item::Instrument | Item::Rig | Item::Plugin);
        let cell = all_of(self).find(|p| p.family() == Family::Cells);
        match (here, cell) {
            (Some(p), _) => Ok(Land::Place(p)),
            (None, Some(p)) if plays => Ok(Land::Place(p)),
            _ if plays && self.voice => Ok(Land::Voice(self.seat.way)),
            _ if plays => Err(self.unplayed().into()),
            _ => Err(match self.seat.left {
                Some(Item::Insert(_)) if family == Family::Modules => row::LAST,
                _ => row::stands(family).unwrap_or(STAYS),
            }
            .into()),
        }
    }
}
fn all_of(g: &Gap) -> impl Iterator<Item = Place> + '_ {
    g.places.iter().chain(&g.full).copied()
}

impl Studio {
    /// A press on a card. What it does is done when the button comes up, as the
    /// card can be dragged until then.
    pub(super) fn carry_press(&mut self, card: usize, (x, y): (f32, f32)) -> Result<()> {
        let plan = self.plan();
        let row = plan.rows.get(card).context(GONE)?.clone();
        // One of several that are chosen takes the others along.
        let picked = self.chosen_devices();
        let own = |r: &Row| (r.way, r.item) == (row.way, row.item);
        let rows = match picked.len() > 1 && picked.iter().any(own) {
            true => picked,
            false => vec![row],
        };
        (self.nest.focus, self.nest.cards) = (true, true);
        self.nest.carry = Some(Carry {
            rows,
            track: self.now.track,
            card,
            from: (x, y),
            at: (x, y),
            begun: false,
            over: None,
            tried: None,
            rests: None,
            left: false,
        });
        Ok(())
    }
    /// The card of a module, as the cards of these have a part of their own.
    pub(in crate::studio) fn carry_module(&mut self, n: usize, at: (f32, f32)) -> Result<()> {
        let id = self.lane().and_then(|l| l.sound.module(n)).context(GONE)?.id;
        let card = self.plan().card(Item::Module(id)).context(GONE)?;
        self.carry_press(card, at)
    }
    pub(in crate::studio) fn carry_motion(&mut self, x: f32, y: f32) -> bool {
        let Some(mut c) = self.nest.carry.take() else {
            return false;
        };
        c.at = (x, y);
        let far = (x - c.from.0).abs().max((y - c.from.1).abs()) >= 5.;
        if !c.begun && far {
            c.begun = true;
            self.hover = None;
        }
        if c.begun {
            self.carry_look(&mut c);
            self.status = match &c.over {
                Some(Over { to: Err(why), .. }) => why.clone(),
                Some(o) => format!(
                    "{} {} {}",
                    if o.copy { "Copy" } else { "Move" },
                    c.name(),
                    o.name
                ),
                None => format!("{}   •   Ctrl copies it, Esc leaves it where it is", c.name()),
            };
        }
        self.nest.carry = Some(c);
        true
    }
    /// What is below the pointer, and whether it takes what is carried.
    fn carry_look(&mut self, c: &mut Carry) {
        let copy = self.midi.roll.mods.ctrl;
        let found = self.carry_over(c);
        c.over = found.map(|(mark, name, to)| {
            let to = to.and_then(|to| {
                if !matches!(&c.tried, Some((t, with, _)) if (*t, *with) == (to, copy)) {
                    let why = self.carry_try(c, to, copy).err();
                    c.tried = Some((to, copy, why.map(|e| format!("{e:#}"))));
                }
                match c.tried.as_ref().and_then(|t| t.2.clone()) {
                    Some(why) => Err(why),
                    None => Ok(to),
                }
            });
            Over { mark, name, to, copy }
        });
    }
    /// Do it on a copy of the project, where everything says no that would do
    /// so later on: what a kind can be in, rings, limits.
    fn carry_try(&self, c: &Carry, to: To, copy: bool) -> Result<()> {
        self.editable()?;
        let mut s = self.now.session.clone();
        s.use_phrases_everywhere()?;
        s.bear((c.track, &c.rows), to, copy, 1)?;
        s.conform()?;
        s.settle_folders();
        s.check_whole()?;
        crate::audio::routing::check(&s)
    }
    /// What the pointer waits on, to get to a place that is not in view.
    fn carry_rests(&self, c: &Carry) -> Option<Rest> {
        let hit = self.hit(c.at.0, c.at.1)?;
        Some(match hit.action {
            Action::Device(device::Part::Scroll(d)) => Rest::Scroll(d),
            Action::Tab(t @ (Tab::Devices | Tab::Mixer)) if t != self.tab => Rest::Tab(t),
            _ if self.on_devices() && self.strip_below(c.at.0).is_none() => {
                match self.drop_target(c.at.0, c.at.1)?.0 {
                    Target::Track(i, None) if i != self.now.track => Rest::Track(i),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
    /// Frames are needed while the pointer waits on something.
    pub(in crate::studio) fn carry_waits(&self) -> bool {
        self.nest.carry.as_ref().is_some_and(|c| c.rests.is_some())
    }
    /// A card held for a moment on an arrow of the row scrolls it, on a tab it
    /// opens that page, and on a track it shows the row of that track.
    pub(in crate::studio) fn carry_tick(&mut self) {
        let Some(c) = self.nest.carry.as_ref().filter(|c| c.begun) else {
            return;
        };
        let rest = self.carry_rests(c);
        let (began, from) = (c.rests, c.track);
        let Some(mut c) = self.nest.carry.take() else {
            return;
        };
        // Ctrl goes down and up while the pointer rests.
        let copy = self.midi.roll.mods.ctrl;
        if c.over.as_ref().is_some_and(|o| o.copy != copy) {
            self.carry_look(&mut c);
        }
        match (rest, began) {
            (Some(now), Some((was, since))) if now == was => {
                let wait = if matches!(now, Rest::Scroll(_)) { 350 } else { 600 };
                if since.elapsed().as_millis() >= wait {
                    c.rests = None;
                    c.tried = None;
                    match now {
                        Rest::Scroll(d) => self.device_scroll(d),
                        Rest::Tab(t) => self.tab = t,
                        Rest::Track(i) => {
                            let _ = self.action(Action::Select(i));
                            c.left |= i != from;
                        }
                    }
                }
            }
            (now, _) => c.rests = now.map(|r| (r, Instant::now())),
        }
        self.nest.carry = Some(c);
    }
    #[cfg(test)]
    pub(super) fn carry_wait_over(&mut self) {
        let past = Instant::now().checked_sub(std::time::Duration::from_secs(5));
        if let (Some((_, at)), Some(past)) = (self.nest.carry.as_mut().and_then(|c| c.rests.as_mut()), past) {
            *at = past;
        }
    }
    fn carry_over(&self, c: &Carry) -> Option<(Mark, String, Result<To, String>)> {
        let (x, y) = c.at;
        let own = self.now.track == c.track;
        let first = c.rows.first()?;
        let on_row = self.hits.iter().any(|h| {
            h.action == Action::Device(device::Part::Row) && within(h, x, y)
        });
        if on_row {
            return self.carry_row(c, x);
        }
        if own {
            let row = self.hits.iter().find_map(|h| match h.action {
                Action::Nest(panel::Part::Row(i)) if within(h, x, y) => {
                    Some((i, (y - h.y) / h.h))
                }
                _ => None,
            });
            if let Some((i, share)) = row {
                return self.carry_list(c, i, share);
            }
        }
        let (owner, land, name, hit) = self.carry_strip(first, x, y)?;
        Some((Mark::Area(hit), name, land.map(|land| To { owner, land })))
    }
    /// Over the row: the nearest gap, or what a container holds.
    fn carry_row(&self, c: &Carry, x: f32) -> Option<(Mark, String, Result<To, String>)> {
        let plan = self.plan();
        let item = c.rows.first()?.item;
        let owner = Owner::Track(self.now.track);
        let to = |land: Result<Land, String>| land.map(|land| To { owner, land });
        let card = self.hits.iter().find_map(|h| {
            let i = match h.action {
                Action::Nest(panel::Part::Card(i)) => i,
                Action::Device(device::Part::Open(n)) => {
                    let m = self.lane()?.sound.module(n)?;
                    plan.card(Item::Module(m.id))?
                }
                _ => return None,
            };
            // Its sides are for the places beside it.
            let inner = x >= h.x + h.w * 0.3 && x < h.x + h.w * 0.7;
            inner.then_some(i)
        });
        if let Some((i, r)) = card.and_then(|i| Some((i, plan.rows.get(i)?))) {
            let lead = plan.lead && i == 0;
            let holds = r.folded.is_some() || matches!(r.item, Item::Cell(_) | Item::Chain(..));
            let mine = c.track == self.now.track && c.rows.iter().any(|x| x.item == r.item);
            if holds && !mine && !lead {
                let inside = self.nest_end(item.family(), r, true).map(Land::Place);
                let none = || Err(row::stands(item.family()).unwrap_or(STAYS).to_owned());
                let land = match inside {
                    Some(land) => Ok(land),
                    None => self
                        .inner_gap(r)
                        .map_or_else(none, |g| g.lands(item)),
                };
                return Some((Mark::Card(i), format!("inside {}", r.name), to(land)));
            }
        }
        let near = self.hits.iter().filter_map(|h| match h.action {
            Action::Nest(panel::Part::Gap(i)) => Some((i, (h.x + h.w / 2. - x).abs())),
            _ => None,
        });
        let (i, _) = near.min_by(|a, b| a.1.total_cmp(&b.1))?;
        let gap = plan.gaps.get(i)?;
        // Right beside it nothing would change.
        let ends = (c.rows.first().map(|r| r.item), c.rows.last().map(|r| r.item));
        let beside = gap.seat.right == ends.0 || gap.seat.left == ends.1;
        let here = c.track == gap.seat.track && c.rows[0].way == gap.seat.way;
        if beside && here && !self.midi.roll.mods.ctrl {
            return None;
        }
        let name = self.seat_name(&gap.seat);
        let land = match self.carry_self(c, gap) {
            Some(why) => Err(why.into()),
            None => gap.lands(item),
        };
        Some((Mark::Gap(i), name, to(land)))
    }
    fn inner_gap(&self, r: &Row) -> Option<Gap> {
        let t = self.now.session.tracks.get(self.now.track)?;
        let whole = row::plan(t, (self.now.track, r.way), &|_, _, _| true);
        let card = match r.item {
            Item::Cell(_) => return None,
            _ => whole.card(r.item)?,
        };
        whole.within(card).cloned()
    }
    /// A gap inside of what is carried.
    fn carry_self(&self, c: &Carry, gap: &Gap) -> Option<&'static str> {
        if c.track != gap.seat.track {
            return None;
        }
        let rows = self.tree_whole(c.track);
        let at = |w: Way, i: Item| rows.iter().position(|r| (r.way, r.item) == (w, i));
        let home = gap.seat.home.and_then(|i| at(gap.seat.way, i))?;
        let inside = |r: &Row| {
            let Some(k) = at(r.way, r.item) else {
                return false;
            };
            let deep = rows[k].depth;
            k == home || k < home && rows[k + 1..=home].iter().all(|x| x.depth > deep)
        };
        c.rows.iter().any(inside).then_some(SELF)
    }
    /// Over the list beside the row, by the rules of the list.
    fn carry_list(&self, c: &Carry, i: usize, share: f32) -> Option<(Mark, String, Result<To, String>)> {
        let rows = self.tree();
        let over = rows.get(i)?;
        let item = c.rows.first()?.item;
        let family = item.family();
        let inside = self.nest_end(family, over, true);
        let near = self.nest_near(family, over, false);
        let side = panel::side(share, inside.is_some(), near.is_some());
        let Some(side) = side else {
            let why = row::stands(family).unwrap_or(STAYS);
            return Some((Mark::List(i, Side::Inside), over.name.clone(), Err(why.into())));
        };
        let (place, word) = match side {
            Side::Inside => (inside, "inside"),
            Side::Before => (near, "before"),
            Side::Behind => (self.nest_near(family, over, true), "behind"),
        };
        let owner = Owner::Track(self.now.track);
        let to = place.map(|p| To { owner, land: Land::Place(p) });
        let to = to.ok_or_else(|| STAYS.to_owned());
        Some((Mark::List(i, side), format!("{word} {}", over.name), to))
    }
    /// Over a track, or a strip of the mixer: ahead of the insert below the
    /// pointer, else behind all that is there.
    #[allow(clippy::type_complexity)] // What it says is taken apart right above.
    fn carry_strip(
        &self,
        first: &Row,
        x: f32,
        y: f32,
    ) -> Option<(Owner, Result<Land, String>, String, Hit)> {
        let hit = self.hit(x, y)?;
        let sound = first.item.family() == Family::Modules;
        if let (Action::Strip(_), Some(m)) = (hit.action, self.strip_below(x)) {
            let (owner, way, spot) = self.strip_spot(m, (x, y))?;
            let name = self.mixer.strips.get(usize::from(m))?.name.clone();
            let over = match hit.action {
                Action::Strip(mixer::Part::Insert(..)) => hit,
                _ => {
                    let whole = Action::Strip(mixer::Part::Select(m));
                    self.hits.iter().find(|h| h.action == whole).copied()?
                }
            };
            let land = match (sound, owner) {
                (true, _) => Ok(Land::Place(Place::Module(way, spot))),
                (_, Owner::Track(i)) => self.track_end(i, first.item),
                _ => Err("A bus has no notes, so only sound devices go there".into()),
            };
            return Some((owner, land, format!("to {name}"), over));
        }
        let (target, hit) = self.drop_target(x, y)?;
        let owner = match target {
            Target::Track(i, _) => Owner::Track(i),
            Target::Channel(site) if site.way == Way::default() => site.owner,
            _ => return None,
        };
        let land = match owner {
            Owner::Track(i) => self.track_end(i, first.item),
            Owner::Bus(id) if sound => {
                let at = self.now.session.routing.bus(id)?.effects.modules.len();
                let spot = Spot { home: None, at };
                Ok(Land::Place(Place::Module(Way::default(), spot)))
            }
            _ => Err("A bus has no notes, so only sound devices go there".into()),
        };
        let name = self.site_name((owner, Way::default()).into());
        Some((owner, land, format!("to {name}"), hit))
    }
    /// Behind the last of its kind on a track.
    fn track_end(&self, i: usize, item: Item) -> Result<Land, String> {
        let t = self.now.session.tracks.get(i).ok_or(commands::NO_TRACKS)?;
        if item.family() == Family::Notes && t.sequence().is_err() {
            return Err("This track has no notes, so nothing there works on notes".into());
        }
        let plan = row::plan(t, (i, Way::default()), &|_, _, _| true);
        let outer = plan.gaps.iter().rev().filter(|g| g.seat.home.is_none());
        let mut why = None;
        for g in outer {
            match g.lands(item) {
                Ok(land) => return Ok(land),
                Err(e) => why = Some(e),
            }
        }
        Err(why.unwrap_or_else(|| STAYS.into()))
    }
    pub(in crate::studio) fn carry_release(&mut self) -> Result<()> {
        let Some(mut c) = self.nest.carry.take() else {
            return Ok(());
        };
        if !c.begun {
            return self.card_press(c.card);
        }
        // The key for a copy may have come or gone since.
        self.carry_look(&mut c);
        let Some(over) = c.over else {
            self.status = format!("{} stays where it is", c.name());
            return Ok(());
        };
        match over.to {
            Ok(to) => self.carry_put((c.track, c.rows), to, over.copy, &over.name),
            Err(why) => {
                self.status = why;
                Ok(())
            }
        }
    }
    /// One step: devices, or copies of them, to another place.
    pub(super) fn carry_put(
        &mut self,
        (track, rows): (usize, Vec<Row>),
        to: To,
        copy: bool,
        place: &str,
    ) -> Result<()> {
        let name = match rows.as_slice() {
            [one] => one.name.clone(),
            all => arrange::count(all.len(), "device"),
        };
        let label = format!("{} {name}", if copy { "Copy" } else { "Move" });
        let seed = self.fresh_seed();
        let edit = |s: &mut Session| {
            let done = s.bear((track, &rows), to, copy, seed)?;
            crate::audio::routing::check(s)?;
            Ok(done)
        };
        let ((way, item), lost) = self.arrange_change(&label, edit)?;
        self.status = format!("{label} {place}   •   Ctrl+Z to undo");
        if lost > 0 {
            let lost = arrange::count(lost, "route or curve");
            self.status += &format!("   •   {lost} could not follow");
        }
        if let Owner::Track(i) = to.owner {
            // Its new row is the one to look at.
            self.now.track = i;
            // A layer stays in view among the others.
            let item = if matches!(item, Item::Cell(_)) { Item::Rig } else { item };
            self.tree_go(way, item);
        }
        self.mixer_refresh();
        Ok(())
    }
    /// What is chosen in the row goes to the next track, behind what is there.
    pub fn card_aside(&mut self, d: i32) -> Result<()> {
        let (rows, to, name) = self.aside_to(d)?;
        self.carry_put((self.now.track, rows), to, false, &format!("to {name}"))
    }
    /// What goes there, where to, and what the track is called.
    pub(in crate::studio) fn aside_to(&self, d: i32) -> Result<(Vec<Row>, To, String)> {
        let rows = self.chosen_devices();
        let first = rows.first().context(NOTHING)?.item;
        let track = self.now.track;
        let count = self.now.session.tracks.len() as i64;
        let to = track as i64 + i64::from(d);
        ensure!((0..count).contains(&to), "There is no further track");
        let i = to as usize;
        let goes = matches!(first.family(), Family::Modules | Family::Notes);
        ensure!(goes, REMAINS);
        let land = self.track_end(i, first).map_err(anyhow::Error::msg)?;
        let to = To { owner: Owner::Track(i), land };
        let name = self.now.session.tracks[i].lane.name.clone();
        Ok((rows, to, name))
    }
    /// What is below a card that is on its way.
    pub fn carrying(&self) -> Option<&Over> {
        self.nest.carry.as_ref().filter(|c| c.begun)?.over.as_ref()
    }
    /// Nothing is carried any more, and nothing has moved.
    pub(in crate::studio) fn carry_cancel(&mut self) -> bool {
        let begun = self.nest.carry.as_ref().is_some_and(|c| c.begun);
        if begun {
            if let Some(c) = self.nest.carry.take().filter(|c| c.left) {
                // Back to the row that it is from.
                let _ = self.action(Action::Select(c.track));
            }
            self.status = "It stays where it is".into();
        }
        begun
    }
    /// What is carried, as a file for other programs.
    pub(in crate::studio) fn carried_device(&self) -> Option<(usize, &Row)> {
        let c = self.nest.carry.as_ref().filter(|c| c.begun)?;
        match c.rows.as_slice() {
            [one] => Some((c.track, one)),
            _ => None,
        }
    }
}
fn within(h: &Hit, x: f32, y: f32) -> bool {
    x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h
}
