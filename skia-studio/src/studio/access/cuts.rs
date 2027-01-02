// SPDX-License-Identifier: GPL-3.0-or-later
//! The recording of a zone as a list of its markers in time, and its slices as
//! a table with their values. Both are changed by what the keys and controls
//! of the page do.
use super::{
    model::{Row, Sheet, Way},
    names::room,
    tree::Role,
    *,
};
use midi::instrument::variants::shown;
use sampler::{Key, Mark};

const GONE: &str = "This is no longer there";
fn time(frames: u64) -> String {
    say::value(&told!("{what:.3} s", what = frames as f64 / RATE as f64))
}
/// The heads of the values of a slice.
const VALUES: [&str; crate::audio::instruments::VALUES] = ["Value 1", "Value 2", "Value 3"];

impl Studio {
    pub(super) fn tell_cuts(&self, s: &mut Sheet) {
        use InstrumentPage as P;
        let Some(x) = self.inst() else { return };
        let Some(z) = x.patch.zones.get(x.zone) else { return };
        let page = match x.page {
            P::Wave | P::Slices => s.rooms(&[self.page_room()]),
            _ => return,
        };
        let e = &x.sight;
        if x.page == P::Wave {
            let all = Mark::all(z);
            let chosen = all.iter().position(|m| *m == e.mark);
            let list = room("sample view", Role::List, told!("Markers of {name}", name = z.name));
            let list = s.list(page, &list, all.len(), chosen, |i| {
                let at = all[i].at(z).unwrap_or(0);
                let name = say::list([&*all[i].name(), &time(at)]);
                let mut r = Row::new(format!("sample mark {i}"), name, Way::Cut(all[i]));
                r.steps = true;
                r
            });
            s.tree.nodes[list].about =
                say("One step moves a marker by a hundredth of what is in view").into();
            return;
        }
        let slices = z.slices();
        let chosen = e.cut.slice.min(slices.len().saturating_sub(1));
        let rows = s.around(slices.len(), chosen).map(|i| {
            let (from, to) = slices[i];
            let name = told!("Slice {number}, {from} to {to}", number = i + 1, from = time(from), to = time(to));
            let mut r = Row::new(format!("slice {i}"), name, Way::Slice(i, 0));
            r.chosen = i == chosen;
            (i, r)
        });
        let rows: Vec<_> = rows.collect();
        let heads: Vec<_> = VALUES.into_iter().enumerate().collect();
        let table = room("slices", Role::Table, told!("Slices of {name}", name = z.name));
        let of = [slices.len(), heads.len()];
        let table = s.table(page, &table, &heads, rows, of, |i, c| {
            let text = say::value(&shown(z.worth(i)[c]));
            let mut r = Row::new(format!("slice {i} {c}"), text, Way::Slice(i, c + 1));
            (r.chosen, r.steps) = (i == chosen, true);
            Some(r)
        });
        s.tree.nodes[table].about =
            say("What modulators and effects can go by, for each slice. One step is five percent").into();
    }
    /// The marker is the one that the keys of the page move.
    pub(super) fn mark_go(&mut self, mark: Mark) -> Result<()> {
        let s = self.inst().context(GONE)?;
        let z = s.patch.zones.get(s.zone).context(GONE)?;
        ensure!(Mark::all(z).contains(&mark), GONE);
        self.focus_panel();
        self.mark_choose(mark);
        // Its place comes into view.
        self.more_key(Key::Pick(0))
    }
    pub(super) fn mark_step(&mut self, mark: Mark, d: i32) -> Result<()> {
        self.mark_go(mark)?;
        self.more_key(Key::Carry(d))
    }
    pub(super) fn cut_go(&mut self, i: usize) -> Result<()> {
        let s = self.inst().context(GONE)?;
        let z = s.patch.zones.get(s.zone).context(GONE)?;
        ensure!(i < z.slices().len(), GONE);
        self.focus_panel();
        self.slice_press(i, None);
        Ok(())
    }
    pub(super) fn cut_step(&mut self, i: usize, column: usize, d: i32) -> Result<()> {
        self.cut_go(i)?;
        ensure!(column > 0, "Go to one of its values to change it");
        self.slice_value(column, 19 + column, d, false)
    }
}
