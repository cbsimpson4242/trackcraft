// SPDX-License-Identifier: GPL-3.0-or-later
//! Something new for a gap of the row of devices: a preset, a chain or a
//! plug-in, exactly between the two devices that are beside it. The browser
//! opens with the gap kept, and what is chosen there ends up in it.
use super::{
    edits::Place,
    row::{Gap, Goes, Seat},
    tree::{Family, Item},
    *,
};
use crate::{
    audio::{automation::Owner, plugins::Plugin},
    session::{
        hosted,
        preset::{
            rack::{Done, Put, Rack, Which},
            Kind, Site,
        },
        Track,
    },
};
use browser::take::row_of;
use session::library::query::Filter;

const EFFECT: &str = "An effect goes behind the instrument. This place is for what works on notes";
const PLAYER: &str = "This plug-in changes notes, so it goes right ahead of an instrument";

/// The gap that the browser is open for, with the words for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub seat: Seat,
    /// What can stand there.
    pub fits: Vec<Kind>,
    /// "between A and B", and what it is on.
    pub name: String,
    pub place: String,
}
impl Opening {
    pub(in crate::studio) fn narrow(&self, f: &mut Filter) {
        f.fits = self.fits.clone();
    }
}

/// Whether this gap has a place for what a plug-in does.
pub(in crate::studio) fn hosts(gap: &Gap, plugin: &Plugin) -> Result<()> {
    let (place, why) = match hosted::role(plugin) {
        hosted::Role::Effect => (gap.place(Family::Modules).is_some(), EFFECT),
        hosted::Role::Player => (gap.place(Family::Players).is_some(), PLAYER),
        hosted::Role::Instrument => {
            let cell = gap.place(Family::Cells).is_some();
            (gap.voice || cell, gap.unplayed())
        }
    };
    ensure!(place, why);
    Ok(())
}
impl Track {
    /// Put a checked plug-in into a gap.
    pub(in crate::studio) fn seat_plugin(
        &mut self,
        seat: Seat,
        plugin: Plugin,
        bpm: session::Bpm,
    ) -> Result<(Way, Item)> {
        let gap = seat.gap(self)?;
        let way = seat.way;
        hosts(&gap, &plugin)?;
        match hosted::role(&plugin) {
            hosted::Role::Effect => {
                let Some(Place::Module(way, spot)) = gap.place(Family::Modules) else {
                    anyhow::bail!(EFFECT);
                };
                edits::host_module(self, way, spot, plugin)
            }
            hosted::Role::Player => {
                let Some(Place::Player(way, at)) = gap.place(Family::Players) else {
                    anyhow::bail!(PLAYER);
                };
                self.put_plugin(way, Item::Instrument, edits::Where::Behind, plugin, bpm)?;
                let last = self.lane.within(way.path()).context(row::LOST)?.players.len() - 1;
                self.carry_player(way, last, way, at)?;
                Ok((way, Item::Player(at.min(last))))
            }
            hosted::Role::Instrument => {
                let Some(Place::Cell(way, at)) = gap.place(Family::Cells) else {
                    let to = edits::Where::Instead;
                    return self.put_plugin(way, Item::Instrument, to, plugin, bpm);
                };
                let mut l = Lane::cell(String::new());
                l.plugin = Some(plugin);
                let id = self.seat_cell(way, at, l)?;
                Ok((way, Item::Cell(id)))
            }
        }
    }
    /// A new layer with so many before it. Returns its address.
    pub(in crate::studio) fn seat_cell(&mut self, way: Way, at: usize, lane: Lane) -> Result<u16> {
        let id = self.add_cell(way, None, lane)?;
        let new = self.carry_cell(way.then(id), way, at)?;
        Ok(new.out().context(row::LOST)?.1)
    }
}
impl Session {
    /// Put a preset or a chain into a gap. Returns where that is, and the new
    /// layer if it made one.
    pub(in crate::studio) fn seat_rack(
        &mut self,
        seat: Seat,
        rack: &Rack,
    ) -> Result<(Site, Option<u16>, Done)> {
        let t = self.tracks.get_mut(seat.track).context(commands::NO_TRACKS)?;
        let gap = seat.gap(t)?;
        let l = t.lane.within(seat.way.path()).context(row::LOST)?;
        let (way, put, cell) = match gap.put(l, rack)? {
            Goes::Chain(put) => (seat.way, put, None),
            Goes::Cell(at) => {
                let id = t.seat_cell(seat.way, at, Lane::cell(String::new()))?;
                (seat.way.then(id), Put::After(None), Some(id))
            }
        };
        let site: Site = (Owner::Track(seat.track), way).into();
        let first = l_players(self, seat.track, way);
        let mut done = self.put_rack(site, rack, put)?;
        // Hosted note effects come behind the others, and go on from there.
        if let (Some(Place::Player(_, at)), None) = (gap.place(Family::Players), cell) {
            let t = self.tracks.get_mut(seat.track).context(commands::NO_TRACKS)?;
            for k in 0..rack.players.len() {
                t.carry_player(way, first + k, way, at + k)?;
            }
            if let Some(Which::Player(n)) = &mut done.at {
                *n = *n + at - first;
            }
        }
        Ok((site, cell, done))
    }
}
fn l_players(s: &Session, track: usize, way: Way) -> usize {
    let l = s.tracks.get(track).and_then(|t| t.lane.within(way.path()));
    l.map_or(0, |l| l.players.len())
}

impl Studio {
    /// Open the browser for a gap. What cannot be used there is not listed, and
    /// a gap that takes nothing says why.
    pub(in crate::studio) fn seat_open(&mut self, seat: Seat) -> Result<()> {
        self.editable()?;
        let t = self.now.session.tracks.get(seat.track);
        let gap = seat.gap(t.context(commands::NO_TRACKS)?)?;
        let site = (Owner::Track(seat.track), seat.way).into();
        let open = Opening {
            fits: gap.fits(),
            name: self.seat_name(&seat),
            place: self.site_name(site),
            seat,
        };
        let says = format!(
            "{} {}   •   Type to search, Enter puts it there, Esc cancels",
            gap.takes(),
            open.name
        );
        self.browser_show_for(open)?;
        self.status = says;
        Ok(())
    }
    /// Why a result cannot go into a gap, as far as is known before it is read.
    pub(in crate::studio) fn seat_takes(&self, seat: Seat, kind: Option<Kind>) -> Result<()> {
        let t = self.now.session.tracks.get(seat.track);
        let gap = seat.gap(t.context(commands::NO_TRACKS)?)?;
        match gap.refuses(kind) {
            Some(why) => anyhow::bail!(why),
            None => Ok(()),
        }
    }
    /// Which plug-in of a file goes into a gap: the one that is meant, or the
    /// first that can stand there.
    pub(in crate::studio) fn seat_finds<'a>(
        &self,
        seat: Seat,
        list: &'a [Plugin],
        id: Option<&str>,
    ) -> Result<Option<&'a Plugin>> {
        let t = self.now.session.tracks.get(seat.track);
        let gap = seat.gap(t.context(commands::NO_TRACKS)?)?;
        let mut of = list.iter().filter(|p| id.is_none_or(|id| p.id() == id));
        let first = of.clone().next();
        match of.find(|p| hosts(&gap, p).is_ok()) {
            Some(p) => Ok(Some(p)),
            None => first.map_or(Ok(None), |p| hosts(&gap, p).map(|_| Some(p))),
        }
    }
    /// Put what was read for a gap there, as one step.
    pub(in crate::studio) fn seat_put(
        &mut self,
        rack: &Rack,
        name: &str,
        seat: Seat,
    ) -> Result<(String, Done)> {
        let label = format!("Add {name}");
        let put = |s: &mut Session| {
            let done = s.seat_rack(seat, rack)?;
            crate::audio::routing::check(s)?;
            Ok(done)
        };
        let (site, cell, mut done) = self.arrange_change(&label, put)?;
        self.now.track = seat.track;
        let l = self.now.session.tracks.get(seat.track);
        let l = l.and_then(|t| t.lane.within(site.way.path()));
        let row = match cell {
            Some(id) => Some((seat.way, Item::Cell(id))),
            None => l.and_then(|l| Some((site.way, row_of(l, done.at?)?))),
        };
        if let Some((way, item)) = row {
            self.tree_go(way, item);
        }
        done.lost.dedup();
        Ok((self.site_name(site), done))
    }
}
