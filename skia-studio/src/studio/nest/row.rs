// SPDX-License-Identifier: GPL-3.0-or-later
//! What the row of devices shows, from left to right: a card for every device
//! of the chain on show, and a gap wherever something could stand. Both are
//! made from the list of devices in `tree`, so whatever that learns to show has
//! its card and its gaps here as well. A gap knows all places that it stands
//! for: between a note effect and an instrument there is one for note effects,
//! and behind the instrument one for sound devices.
use super::{
    edits::Place,
    tree::{self, Family, Item, Row},
    *,
};
use crate::{
    audio::{
        automation as auto,
        sound::{self, nest::Spot},
    },
    session::{
        hosted, notefx,
        preset::{
            rack::{Put, Rack, Which},
            Kind,
        },
        rig::Berth,
        Track,
    },
};

pub const LAST: &str = "Older inserts come last. Add a device ahead of the first of them";
const ORDER: &str = "Effects go behind the patch, and note effects ahead of the instrument";
pub const LOST: &str = "This place is gone";

/// A gap by what is around it, so that it is found again after other edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub track: usize,
    pub way: Way,
    /// The container that it is in, or none in the chain itself.
    pub home: Option<Item>,
    /// The devices on both sides of it in the same list.
    pub left: Option<Item>,
    pub right: Option<Item>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub seat: Seat,
    /// How many containers of the row it is in.
    pub depth: usize,
    /// At most one for each family of devices.
    pub places: Vec<Place>,
    /// Those that have no room for one more, only for what is in the same list.
    pub full: Vec<Place>,
    /// What plays the notes can stand here, as nothing does so far.
    pub voice: bool,
    /// Something does, here or elsewhere in the chain.
    pub plays: bool,
    /// The patch of the chain can.
    pub patch: bool,
    /// Why nothing fits.
    pub why: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// By the place among the rows of the plan.
    Card(usize),
    /// By the place among its gaps.
    Gap(usize),
}
/// A container whose content is in the row: its card, and the pieces from that
/// to the end of what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub card: usize,
    pub from: usize,
    pub to: usize,
    pub depth: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub rows: Vec<Row>,
    pub gaps: Vec<Gap>,
    pub pieces: Vec<Piece>,
    pub spans: Vec<Span>,
    /// The first card is the layer that the chain is in, and leads out of it.
    pub lead: bool,
}

struct Build<'a> {
    l: &'a Lane,
    track: usize,
    way: Way,
    plan: Plan,
}
impl Build<'_> {
    /// The devices next to each other from a row on, and everything in them.
    /// Returns the first row behind them.
    fn list(&mut self, mut at: usize, home: Option<Item>, depth: usize) -> usize {
        let first = at;
        let deep = match home {
            Some(_) => depth,
            None => self.plan.rows.get(at).map_or(0, |r| r.depth),
        };
        let mut kids = vec![];
        for (i, r) in self.plan.rows.iter().enumerate().skip(first) {
            match r.depth.cmp(&deep) {
                std::cmp::Ordering::Less => break,
                std::cmp::Ordering::Equal => kids.push(i),
                std::cmp::Ordering::Greater => {}
            }
        }
        let items: Vec<Item> = kids.iter().map(|&i| self.plan.rows[i].item).collect();
        // The chains of a container stay beside each other as they are.
        let heads = items.iter().any(|i| matches!(i, Item::Chain(..)));
        for k in 0..=kids.len() {
            if !heads {
                let gap = self.gap(home, &items, k, deep);
                self.plan.pieces.push(Piece::Gap(self.plan.gaps.len()));
                self.plan.gaps.push(gap);
            }
            let Some(&card) = kids.get(k) else { break };
            let from = self.plan.pieces.len();
            self.plan.pieces.push(Piece::Card(card));
            at = card + 1;
            if self.plan.rows[card].folded == Some(false) {
                at = self.list(at, Some(items[k]), deep + 1);
                self.plan.spans.push(Span {
                    card,
                    from,
                    to: self.plan.pieces.len(),
                    depth: deep,
                });
            }
        }
        at
    }
    fn gap(&self, home: Option<Item>, items: &[Item], k: usize, depth: usize) -> Gap {
        let seat = Seat {
            track: self.track,
            way: self.way,
            home,
            left: k.checked_sub(1).map(|k| items[k]),
            right: items.get(k).copied(),
        };
        let mut gap = Gap {
            seat,
            depth,
            places: vec![],
            full: vec![],
            voice: false,
            plays: false,
            patch: false,
            why: None,
        };
        match home {
            None => self.open(&mut gap, items, k),
            Some(home) => self.inside(&mut gap, home, k),
        }
        // Of several places each can be full.
        let full: Vec<_> = gap.places.iter().map(|p| self.full(p)).collect();
        let all = std::mem::take(&mut gap.places).into_iter().zip(&full);
        for (place, why) in all {
            match why {
                None => gap.places.push(place),
                Some(_) => gap.full.push(place),
            }
        }
        // Devices of older projects are only moved, and nobody adds one.
        let old = |p: &Place| matches!(p, Place::Insert(_));
        if gap.places.iter().all(old) && !gap.voice && !gap.patch {
            let why = full.into_iter().flatten().next();
            // Where a chain is not full, the order of its parts is the reason.
            let plays = self.l.plugin.as_ref().is_some_and(|p| p.instrument());
            let order = match gap.seat.left {
                Some(Item::Insert(_)) => LAST,
                Some(Item::Plugin) if !plays => LAST,
                _ => ORDER,
            };
            gap.why = Some(why.unwrap_or_else(|| order.into()));
        }
        gap
    }
    /// Places in the chain itself: note effects first, hosted ones behind them,
    /// then what plays the notes, the patch, the sound devices and at last the
    /// devices of older projects.
    fn open(&self, gap: &mut Gap, items: &[Item], k: usize) {
        let (before, behind) = items.split_at(k);
        let own = self.l.plugin.as_ref().is_some_and(|p| p.instrument());
        let stage = |i: &Item| match i {
            Item::Notes(_) => 0,
            Item::Player(_) => 1,
            Item::Instrument | Item::Rig | Item::Cell(_) => 2,
            Item::Plugin if own => 2,
            Item::Patch => 3,
            Item::Module(_) | Item::Chain(..) => 4,
            Item::Insert(_) => 5,
            Item::Plugin => 6,
        };
        // Everything up to a stage is before, and everything from it on behind.
        let fits = |s: u8| {
            before.iter().all(|i| stage(i) <= s) && behind.iter().all(|i| stage(i) >= s)
        };
        let count = |f: Family| before.iter().filter(|i| i.family() == f).count();
        if fits(0) {
            let at = count(Family::Notes);
            gap.places.push(Place::Notes(self.way, Berth { home: None, at }));
        }
        if fits(1) && self.l.rigged().is_none() {
            gap.places.push(Place::Player(self.way, count(Family::Players)));
        }
        let plays = behind.iter().chain(before).any(|i| match i {
            Item::Instrument => !self.l.mute_keys(),
            i => stage(i) == 2,
        });
        (gap.plays, gap.voice) = (plays, fits(2) && !plays);
        gap.patch = fits(3) && self.l.modular.nodes.is_empty();
        if fits(4) {
            let at = count(Family::Modules);
            gap.places.push(Place::Module(self.way, Spot { home: None, at }));
        }
        if fits(5) && self.way == Way::default() {
            gap.places.push(Place::Insert(count(Family::Inserts)));
        }
    }
    fn inside(&self, gap: &mut Gap, home: Item, at: usize) {
        gap.places.extend(match home {
            Item::Module(id) => {
                let home = Some((id, 0));
                Some(Place::Module(self.way, Spot { home, at }))
            }
            Item::Chain(id, n) => {
                let home = Some((id, n));
                Some(Place::Module(self.way, Spot { home, at }))
            }
            Item::Notes(id) => Some(Place::Notes(self.way, Berth { home: Some(id), at })),
            Item::Rig => Some(Place::Cell(self.way, at)),
            _ => None,
        });
    }
    /// Why one more does not go to a place.
    fn full(&self, p: &Place) -> Option<String> {
        match p {
            Place::Module(_, spot) => {
                let p = &self.l.sound;
                if p.len() >= sound::MAX_MODULES {
                    return Some(sound::nest::FULL.into());
                }
                let (id, _) = spot.home?;
                let i = p.index_of(id)?;
                let layers = p.module(i).is_some_and(|m| m.kind.layered());
                let deep = p.path(i).len() + 1 + usize::from(layers);
                (deep >= sound::MAX_DEPTH).then(|| sound::nest::DEEP.into())
            }
            Place::Notes(..) => {
                let fx = self.l.sequence.as_ref().map(|q| &q.fx)?;
                (!fx.takes()).then(notefx::Chain::full)
            }
            Place::Cell(..) => {
                let r = self.l.rig.as_ref()?;
                let full = r.cells.len() >= *r.kind.room().end();
                full.then(|| r.kind.full().into())
            }
            Place::Player(..) => {
                let most = hosted::MAX_PLAYERS;
                let full = self.l.players.len() >= most;
                full.then(|| format!("Up to {most} note effects in front of an instrument"))
            }
            Place::Insert(_) => None,
        }
    }
}

/// The cards and gaps of a chain. `open` tells whether what a device holds is
/// in the row, as in the list.
pub fn plan(
    t: &Track,
    (track, way): (usize, Way),
    open: &dyn Fn(Way, Item, bool) -> bool,
) -> Plan {
    let Some(l) = t.lane.within(way.path()) else {
        return Plan::default();
    };
    let mut rows: Vec<Row> = vec![];
    // The layer that it is in, as the list has it.
    if let Some((out, id)) = way.out() {
        if let Some(around) = t.lane.within(out.path()) {
            let all = tree::lane_rows(around, out, &|w, i, _| w == out && i == Item::Rig);
            let lead = all.into_iter().find(|r| r.item == Item::Cell(id));
            rows.extend(lead.map(|r| Row {
                depth: 0,
                folded: None,
                ..r
            }));
        }
    }
    let lead = !rows.is_empty();
    // What is in the layers of a container has a row of its own.
    let own = tree::lane_rows(l, way, open).into_iter();
    rows.extend(own.filter(|r| r.way == way).map(|r| match r.item {
        Item::Cell(_) => Row { folded: None, ..r },
        _ => r,
    }));
    let rests = t.lane.chain_rests(way);
    rows.iter_mut().for_each(|r| r.rests |= rests);
    let pieces = match lead {
        true => vec![Piece::Card(0)],
        false => vec![],
    };
    let mut b = Build {
        l,
        track,
        way,
        plan: Plan {
            rows,
            pieces,
            lead,
            ..Plan::default()
        },
    };
    b.list(usize::from(lead), None, 0);
    b.plan
}
impl Plan {
    /// The card of a device.
    pub fn card(&self, item: Item) -> Option<usize> {
        let own = self.rows.iter().skip(usize::from(self.lead));
        own.clone()
            .position(|r| r.item == item)
            .map(|i| i + usize::from(self.lead))
    }
    /// The gap beside a card, and the one at the end of what it holds.
    pub fn beside(&self, card: usize, behind: bool) -> Option<&Gap> {
        let item = self.rows.get(card)?.item;
        self.gaps.iter().find(|g| match behind {
            true => g.seat.left == Some(item),
            false => g.seat.right == Some(item),
        })
    }
    pub fn within(&self, card: usize) -> Option<&Gap> {
        let item = self.rows.get(card)?.item;
        let of = |g: &&Gap| g.seat.home == Some(item) && g.seat.right.is_none();
        self.gaps.iter().find(of)
    }
}
impl Seat {
    /// What can stand there now.
    pub fn gap(&self, t: &Track) -> Result<Gap> {
        let all = plan(t, (self.track, self.way), &|_, _, _| true).gaps;
        let same = |g: &&Gap| g.seat.home == self.home;
        let near = |g: &&Gap| {
            self.left.is_some() && g.seat.left == self.left
                || self.right.is_some() && g.seat.right == self.right
        };
        let list = || all.iter().filter(same);
        let found = list().find(|g| g.seat == *self).or(list().find(near));
        // A list that was empty has one place, whatever came there meanwhile.
        let bare = self.left.is_none() && self.right.is_none();
        let found = found.or(list().next_back().filter(|_| bare));
        let gap = found.context(LOST)?.clone();
        match &gap.why {
            Some(why) => anyhow::bail!("{why}"),
            None => Ok(gap),
        }
    }
}

/// Where the parts of a preset go that is put into a gap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goes {
    /// Into the chain on the same way.
    Chain(Put),
    /// Into a layer of its own, with so many before it.
    Cell(usize),
}
const PLAYED: &str =
    "An instrument plays the notes here already. Replace it, or wrap it in layers";
pub const DEVICES: &str = "Only devices can stand here";
const NOTES: &str = "Note effects go ahead of the instrument";
const SOUNDS: &str = "Sound devices go behind the instrument";
const VOICE: &str = "An instrument goes behind the note effects and ahead of the sound devices";
const LAYERS: &str = "Only what has an instrument makes a layer here";
const PATCH: &str = "The patch of a track goes right behind its instrument, and there is one";
const OLDER: &str = "Filters, drives and delays of older projects go behind the sound devices";

impl Place {
    pub fn family(&self) -> Family {
        match self {
            Self::Module(..) => Family::Modules,
            Self::Notes(..) => Family::Notes,
            Self::Cell(..) => Family::Cells,
            Self::Player(..) => Family::Players,
            Self::Insert(_) => Family::Inserts,
        }
    }
}
/// Where devices of a family stand, for those that are somewhere else.
pub fn stands(family: Family) -> Option<&'static str> {
    Some(match family {
        Family::Modules => SOUNDS,
        Family::Notes => NOTES,
        Family::Players => "A plug-in for notes goes right ahead of the instrument",
        Family::Cells => "A layer goes beside other layers of instruments",
        Family::Inserts => OLDER,
        Family::Single => return None,
    })
}

impl Gap {
    pub fn place(&self, family: Family) -> Option<Place> {
        self.places.iter().find(|p| p.family() == family).copied()
    }
    /// The sorts of things that the browser has for it.
    pub fn fits(&self) -> Vec<Kind> {
        let (sounds, cells) = (self.place(Family::Modules), self.place(Family::Cells));
        let (notes, players) = (self.place(Family::Notes), self.place(Family::Players));
        let all = Kind::ALL.into_iter();
        all.filter(|k| match k {
            Kind::Device => sounds.is_some(),
            Kind::Chain => sounds.is_some() || cells.is_some() || self.voice,
            Kind::Notes => notes.is_some() || players.is_some(),
            Kind::Instrument | Kind::Kit => self.voice || cells.is_some(),
            Kind::Plugin => sounds.or(cells).or(players).is_some() || self.voice,
            Kind::Patch => self.patch,
            _ => false,
        })
        .collect()
    }
    /// The same in words, for what explains the place.
    pub fn takes(&self) -> String {
        let mut all = vec![];
        if self.place(Family::Notes).or(self.place(Family::Players)).is_some() {
            all.push("note effects");
        }
        if self.voice {
            all.push("an instrument");
        }
        if self.place(Family::Cells).is_some() {
            all.push("a layer with an instrument");
        }
        if self.place(Family::Modules).is_some() {
            all.push("effects");
        }
        match all.as_slice() {
            [] => self.why.clone().unwrap_or_default(),
            [one] => format!("Takes {one}"),
            [most @ .., last] => format!("Takes {} or {last}", most.join(", ")),
        }
    }
    /// How a preset goes in here. Whatever is in it has to be able to stand
    /// here, or all of it is refused.
    pub fn put(&self, l: &Lane, rack: &Rack) -> Result<Goes> {
        let host = rack.plugin.as_ref().map(|p| p.0.instrument());
        let plays = rack.voice.is_some() || rack.rigged().is_some() || host == Some(true);
        let sounds = !rack.sound.is_empty() || host == Some(false);
        let notes = !rack.notes.is_empty();
        ensure!(rack.count() > 0, DEVICES);
        ensure!(rack.pad.is_none(), "A drum goes on a pad of a drum machine");
        if let Some(Place::Cell(_, at)) = self.place(Family::Cells) {
            ensure!(plays, LAYERS);
            return Ok(Goes::Cell(at));
        }
        ensure!(!plays || self.voice, self.unplayed());
        let spot = self.place(Family::Modules);
        let berth = self.place(Family::Notes);
        ensure!(!sounds || spot.is_some(), SOUNDS);
        ensure!(!notes || berth.is_some(), NOTES);
        let players = !rack.players.is_empty();
        ensure!(!players || self.place(Family::Players).is_some(), NOTES);
        ensure!(rack.modular.nodes.is_empty() || self.patch, PATCH);
        let older = !rack.chain.is_empty();
        ensure!(!older || self.place(Family::Inserts).is_some(), OLDER);
        // With several families it is between them: behind all note effects and
        // ahead of all sound devices.
        let several = [plays, sounds, notes, players].iter().filter(|x| **x).count() > 1;
        Ok(Goes::Chain(match (spot, berth) {
            _ if several => Put::Front,
            (Some(Place::Module(_, s)), _) if sounds => module_put(l, s),
            (_, Some(Place::Notes(_, b))) if notes => notes_put(l, b),
            _ if older => match self.place(Family::Inserts) {
                Some(Place::Insert(i)) if i < l.chain.len() => Put::Before(Which::Insert(i)),
                _ => Put::After(None),
            },
            _ => Put::After(None),
        }))
    }
    /// Why no instrument goes in here.
    pub fn unplayed(&self) -> &'static str {
        match self.plays {
            true => PLAYED,
            false => VOICE,
        }
    }
    /// Why nothing of a sort does, which the browser asks before it reads it.
    pub fn refuses(&self, kind: Option<Kind>) -> Option<&'static str> {
        let Some(kind) = kind else {
            return Some(DEVICES);
        };
        if self.fits().contains(&kind) {
            return None;
        }
        Some(match kind {
            _ if self.place(Family::Cells).is_some() => LAYERS,
            Kind::Device | Kind::Chain => SOUNDS,
            Kind::Notes => NOTES,
            Kind::Instrument | Kind::Kit => self.unplayed(),
            Kind::Patch => PATCH,
            Kind::Plugin => "No plug-in can stand here",
            _ => DEVICES,
        })
    }
}
fn module_put(l: &Lane, s: Spot) -> Put {
    let list = l.sound.chain(s.home).unwrap_or_default();
    let at = |i: usize| list.get(i).map(|m| Which::Module(m.id));
    match (at(s.at), s.at.checked_sub(1).and_then(at), s.home) {
        (Some(next), ..) => Put::Before(next),
        (None, Some(last), _) => Put::After(Some(last)),
        (None, None, Some((id, n))) => Put::Inside(Which::Module(id), n),
        (None, None, None) => Put::Front,
    }
}
fn notes_put(l: &Lane, b: Berth) -> Put {
    let mut l = l.clone();
    auto::settle_notes(&mut l);
    let Some(fx) = l.sequence.as_ref().map(|q| &q.fx) else {
        return Put::After(None);
    };
    let home = b.home.and_then(|id| fx.place(id));
    let list = match home.and_then(|at| fx.get(at)) {
        Some(d) => d.inside(),
        None => &fx.0,
    };
    let at = |i: usize| list.get(i).and_then(|d| fx.place(d.id)).map(Which::Notes);
    match (at(b.at), b.at.checked_sub(1).and_then(at), home) {
        (Some(next), ..) => Put::Before(next),
        (None, Some(last), _) => Put::After(Some(last)),
        (None, None, Some(i)) => Put::Inside(Which::Notes(i), 0),
        (None, None, None) => Put::After(None),
    }
}

impl Studio {
    /// Whether what a device holds is in the row. What the chain on show is in
    /// has been opened, whatever the list says.
    pub fn plan(&self) -> Plan {
        let track = self.now.track;
        let Some(t) = self.now.session.tracks.get(track) else {
            return Plan::default();
        };
        plan(t, (track, self.way()), &|way, item, usual| {
            self.nest.opens(track, way, item, usual)
        })
    }
    /// What is on both sides of a gap, for its name.
    pub fn seat_name(&self, seat: &Seat) -> String {
        let t = self.now.session.tracks.get(seat.track);
        let plan = t.map(|t| plan(t, (seat.track, seat.way), &|_, _, _| true));
        let plan = plan.unwrap_or_default();
        let name = |i: Option<Item>| {
            let r = plan.rows.get(plan.card(i?)?)?;
            Some(r.name.clone())
        };
        match (name(seat.left), name(seat.right), name(seat.home)) {
            (Some(a), Some(b), _) => format!("between {a} and {b}"),
            (None, Some(b), _) => format!("before {b}"),
            (Some(a), None, _) => format!("behind {a}"),
            (None, None, Some(home)) => format!("inside {home}"),
            (None, None, None) => "as the first device".into(),
        }
    }
}
