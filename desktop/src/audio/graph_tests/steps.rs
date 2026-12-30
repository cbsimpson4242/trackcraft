// SPDX-License-Identifier: GPL-3.0-or-later
//! What later note effects have beside the settings that a device always writes
//! down: settings that came later, rows of steps and strokes. The songs made by
//! chance get all of it from here.
use super::{Dice, Effector, Note};
use crate::session::notefx::{
    rows::{own, ROWS},
    strokes::strum,
};

/// Give an effect whatever it may have. Any other kind stays as it is, and
/// takes nothing from the dice.
pub(super) fn stir(d: &mut Dice, fx: &mut Effector) {
    let specs = fx.kind.specs();
    let mut new = fx.clone();
    for (i, spec) in specs.iter().enumerate().skip(fx.values.len()) {
        if d.one(2) {
            let v = spec.min + d.of(spec.steps() as usize + 1) as i16;
            new = new.with(i, v);
        }
    }
    if new.kind == Note::Rows {
        for row in 0..ROWS {
            if d.one(2) {
                new.shake_row(row, d.next());
            }
        }
    }
    if new.kind == Note::Strum && d.one(2) {
        new = new.with(strum::PATTERN, 1);
        new.shake_strokes(d.next());
    }
    new.trim();
    *fx = new;
}
/// What the effects of some songs had, so that none of it is left out by chance.
#[derive(Default)]
pub(super) struct Seen {
    pub rows: usize,
    pub ways: [bool; 4],
    pub strums: usize,
    pub early: usize,
}
impl Seen {
    pub fn note(&mut self, fx: &Effector) {
        match fx.kind {
            Note::Rows => {
                for (r, _) in fx.rows.iter().enumerate().filter(|r| !r.1.is_empty()) {
                    self.rows += 1;
                    let way = fx.get(crate::session::notefx::rows::at(r, own::WAY));
                    self.ways[way as usize] = true;
                }
            }
            Note::Strum => self.strums += usize::from(fx.get(strum::PATTERN) != 0),
            Note::Humanize => self.early += usize::from(fx.get(4) > 0),
            _ => {}
        }
    }
    pub fn all(&self) -> bool {
        self.rows > 5 && self.ways == [true; 4] && self.strums > 1 && self.early > 1
    }
}
