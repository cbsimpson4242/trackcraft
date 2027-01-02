// SPDX-License-Identifier: GPL-3.0-or-later
//! The steps of a note effect, and the three controls below a histogram of the
//! inspector. The steps of the chosen row are a list, and the rows are another.
use super::{
    model::{Focus, Row, Sheet, Way},
    names::{room, Card, Room},
    tree::Role,
    *,
};
use crate::session::notefx::{
    rows::{at, own, ROWS},
    Kind,
};
use inspector::{spread::Dial, Field};

impl Studio {
    fn step_rooms(&self, name: &'static str) -> Vec<Room> {
        vec![self.page_room(), room(name, Role::List, name)]
    }
    pub(super) fn steps_card(&self, part: rows::Part) -> Option<Card> {
        let d = self.rows_device()?;
        // What is on the screen may still be that of a device before this one.
        let most = d.kind.specs().len();
        if at(ROWS - 1, own::MUTE).max(at(ROWS - 1, own::PLAYS)) >= most {
            return None;
        }
        let says = |r: usize, k: usize| d.kind.specs()[at(r, k)].show(d.get(at(r, k)));
        Some(match part {
            // Told as a list, whether it is in view or not.
            rows::Part::Cell(..) => return None,
            rows::Part::Row(r) => {
                let r = usize::from(r);
                let key = match d.get(at(r, own::PLAYS)) {
                    0 => says(r, own::KEY),
                    _ => says(r, own::PLAYS),
                };
                let name = told!("Row {number}, {what}", number = r + 1, what = say::value(&key));
                let mut c = Card::new(Role::ListItem, name, self.step_rooms("Rows"));
                c.chosen = self.rows_sight().row == r;
                c
            }
            rows::Part::Mute(r) => {
                let on = d.get(at(r.into(), own::MUTE)) != 0;
                let name = told!("Mute row {number}", number = r + 1);
                Card::new(Role::Toggle, name, vec![self.page_room()]).on(on)
            }
        })
    }
    /// The steps of the chosen row. The one that is chosen has the keys, if the
    /// steps have them.
    pub(super) fn tell_steps(&self, s: &mut Sheet, hits: &[Hit]) -> Option<Focus> {
        let d = self.rows_device()?;
        let strum = d.kind == Kind::Strum;
        let sight = self.rows_sight();
        let row = if strum { 0 } else { sight.row.min(ROWS - 1) };
        let count = rows::steps(&d, row);
        let chosen = sight.step.min(count.max(1) - 1);
        let name = match strum {
            true => say("Strokes").into(),
            false => told!("Steps of row {row}", row = row + 1),
        };
        let page = s.rooms(&[self.page_room()]);
        let about = self.about(&help::Place::topic("page.step-rows"));
        s.list(page, &room("steps", Role::List, name), count, Some(chosen), |i| {
            let name = say::status(&rows::told(&d, (row, i)));
            let mut r = Row::new(format!("step {row} {i}"), name, Way::Step(row, i));
            r.about.clone_from(&about);
            r.steps = true;
            r
        });
        let mut told = vec![row];
        for h in hits {
            let Action::Rows(rows::Part::Cell(r, _)) = h.action else { continue };
            let r = usize::from(r);
            if !strum && !told.contains(&r) {
                told.push(r);
                self.tell_row(s, page, &d, r);
            }
        }
        Some(Focus::Key(format!("step {row} {chosen}")))
    }
    /// The steps of another row that is in view.
    fn tell_row(&self, s: &mut Sheet, page: usize, d: &crate::session::notefx::Device, row: usize) {
        let all = room(format!("steps {row}"), Role::List, told!("Steps of row {row}", row = row + 1));
        s.list(page, &all, rows::steps(d, row), None, |i| {
            let name = say::status(&rows::told(d, (row, i)));
            let mut r = Row::new(format!("step {row} {i}"), name, Way::Step(row, i));
            r.steps = true;
            r
        });
    }
    /// One of the controls below the histogram in row `k`.
    pub(super) fn dial_card(&self, k: usize, dial: Dial) -> Option<Card> {
        let r = self.inspector.rows.get(k)?;
        let Field::Spread(of, value) = r.field else {
            return None;
        };
        let rooms = vec![
            room("side", Role::Panel, "Inspector"),
            room(format!("side {section}", section = r.section), Role::Panel, r.section),
        ];
        let name = told!("{dial} of {label}", dial = dial.name(), label = lang::lower(&r.label));
        let says = self.inspector.spread.says(of, value, dial);
        let mut c = Card::new(Role::Spin, name, rooms).value(&says);
        c.steps = true;
        Some(c)
    }
}
