// SPDX-License-Identifier: GPL-3.0-or-later
//! The map of a sampler as a table: a zone in each row, and in its columns the
//! keys and velocities that play it. Each of them is raised and lowered by the
//! same edit as its edge in the picture.
use super::{
    model::{Row, Sheet, Way},
    names::room,
    tree::Role,
    *,
};
use crate::audio::instruments::Zone;
use sampler::{Key, Side};

/// The columns, with the edit that a step makes.
type Edit = fn(i32) -> Key;
const COLUMNS: [(&str, Option<Edit>); 7] = [
    ("Lowest key", Some(|d| Key::Edge(Side::Low, d))),
    ("Highest key", Some(|d| Key::Edge(Side::High, d))),
    ("Softest velocity", Some(|d| Key::Edge(Side::Soft, d))),
    ("Loudest velocity", Some(|d| Key::Edge(Side::Loud, d))),
    ("Recorded on", Some(Key::Root)),
    ("Turn", None),
    ("Loop", None),
];
fn key(k: u8) -> String {
    say::key(&crate::workspace::key_name(k))
}
fn cell(z: &Zone, column: usize) -> String {
    match column {
        0 => key(z.low),
        1 => key(z.high),
        2 => z.soft.to_string(),
        3 => z.loud.to_string(),
        4 => key(z.root),
        5 if z.turn == 0 => say("always").into(),
        5 => told!("turn {turn}", turn = z.turn),
        _ if z.repeat.is_some() => say("on").into(),
        _ => say("off").into(),
    }
}

impl Studio {
    pub(super) fn tell_zones(&self, s: &mut Sheet) {
        use InstrumentPage as P;
        let Some(x) = self.inst() else { return };
        if !matches!(x.page, P::Zones | P::Map | P::Wave | P::Setup | P::ZoneStretch) {
            return;
        }
        let zones = &x.patch.zones;
        let page = s.rooms(&[self.page_room()]);
        let all = room("zones", Role::Table, "Zones");
        let chosen = self.zones_chosen();
        let on = |i: usize| i == x.zone || chosen.contains(&i);
        let rows = s.around(zones.len(), x.zone).map(|i| {
            let z = &zones[i];
            let name = say::list([
                &*told!("Zone {number} {name}", number = i + 1, name = z.name),
                &told!("keys {low} to {high}", low = key(z.low), high = key(z.high)),
                &told!("velocities {low} to {high}", low = z.soft, high = z.loud),
            ]);
            let mut r = Row::new(format!("zone {i}"), name, Way::Zone(i, 0));
            r.chosen = on(i);
            (i, r)
        });
        let rows: Vec<_> = rows.collect();
        let heads: Vec<_> = COLUMNS.iter().map(|c| c.0).enumerate().collect();
        let of = [zones.len(), COLUMNS.len()];
        let table = s.table(page, &all, &heads, rows, of, |i, c| {
            let way = Way::Zone(i, c + 1);
            let mut r = Row::new(format!("zone {i} {c}"), cell(&zones[i], c), way);
            (r.chosen, r.steps) = (on(i), COLUMNS[c].1.is_some());
            Some(r)
        });
        s.tree.nodes[table].about = self.about(&help::Place::topic("page.sampler"));
    }
    /// The zone is the one that the keys and the other pages are about.
    pub(super) fn zone_go(&mut self, i: usize) -> Result<()> {
        let s = self.inst().context("This is no longer there")?;
        ensure!(i < s.patch.zones.len(), "This is no longer there");
        self.focus_panel();
        self.midi.inst.zone = i;
        Ok(())
    }
    pub(super) fn zone_step(&mut self, i: usize, column: usize, d: i32) -> Result<()> {
        self.zone_go(i)?;
        let edit = column.checked_sub(1).and_then(|c| COLUMNS.get(c)?.1);
        let edit = edit.context("Go to one of its columns to change it")?;
        self.more_key(edit(d))?;
        let s = self.inst().context("This is no longer there")?;
        if let Some(z) = s.patch.zones.get(i) {
            let (name, value) = (COLUMNS[column - 1].0, cell(z, column - 1));
            self.status = said!("{name}: {value}", name, value);
        }
        Ok(())
    }
}
