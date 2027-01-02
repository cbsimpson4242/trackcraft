// SPDX-License-Identifier: GPL-3.0-or-later
//! The graph of a device as a table: each point that can be dragged, such as a
//! band of an equalizer, with what it changes across, up and in its width. Each
//! of them is raised and lowered as the keys of the page do it.
use super::{
    model::{Row, Sheet, Way},
    names::room,
    tree::Role,
    *,
};
use device::Key;

const COLUMNS: [&str; 3] = ["Across", "Up", "Width"];

impl Studio {
    pub(super) fn tell_bands(&self, s: &mut Sheet) {
        let Some(shown) = self.viewer.shown.first().filter(|_| self.device_open()) else {
            return;
        };
        let (m, all) = (&shown.module, &shown.handles);
        if all.is_empty() {
            return;
        }
        let specs = m.kind.specs();
        let chosen = self.device_point();
        let parts = |i: usize| [all[i].across, all[i].up, all[i].wide];
        let said = |n: usize| told!("{name} {value}", name = specs[n].name, value = say::value(&specs[n].show(m.params[n])));
        let rows = (0..all.len()).map(|i| {
            let words: Vec<String> = parts(i).into_iter().flatten().map(said).collect();
            let words = words.iter().map(String::as_str);
            let name = told!("Point {number}", number = i + 1);
            let off = if all[i].on { "" } else { say("off") };
            let name = say::list([name.as_str(), off].into_iter().chain(words));
            let mut r = Row::new(format!("band {i}"), name, Way::Band(i, 0));
            r.chosen = chosen == Some(i);
            (i, r)
        });
        let rows: Vec<_> = rows.collect();
        let mut rooms = self.group("Graph");
        rooms.push(room("bands", Role::Table, told!("Points of {name}", name = m.kind.name())));
        let table = rooms.pop().unwrap();
        let parent = s.rooms(&rooms);
        let heads: Vec<_> = COLUMNS.into_iter().enumerate().collect();
        let of = [all.len(), COLUMNS.len()];
        s.table(parent, &table, &heads, rows, of, |i, c| {
            let n = parts(i)[c];
            let text = n.map_or(say("nothing").into(), said);
            let mut r = Row::new(format!("band {i} {c}"), text, Way::Band(i, c + 1));
            (r.chosen, r.steps, r.off) = (chosen == Some(i), n.is_some(), n.is_none());
            Some(r)
        });
    }
    pub(super) fn band_go(&mut self, i: usize) -> Result<()> {
        ensure!(self.device_open(), "This is no longer there");
        self.focus_panel();
        let now = self.device_point().context("This is no longer there")?;
        self.device_key(Key::Point(i as i32 - now as i32))
    }
    pub(super) fn band_step(&mut self, i: usize, column: usize, d: i32) -> Result<()> {
        self.band_go(i)?;
        self.device_key(match column {
            1 => Key::Across(d, false),
            2 => Key::Up(d, false),
            3 => Key::Wide(d, false),
            _ => bail!("Go to one of its columns to change it"),
        })
    }
}
