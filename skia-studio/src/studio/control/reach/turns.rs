// SPDX-License-Identifier: GPL-3.0-or-later
//! How far the clips of the launcher are, for pads, displays and clients.
use super::super::places::Turn;
use super::*;

impl Reach<'_> {
    pub(super) fn cell_turn(&self, i: usize, j: usize, what: Turn) -> Value {
        let live = &self.a.live;
        let number = |n: Option<u64>| n.map_or(Value::None, |n| (n as usize).into());
        let taken = live.taken(i, j);
        // Music and automation of a track go round by themselves.
        let row = live.seat(i, j);
        let count = || match live.sounding(row) == Some(j) {
            true => live.count(row),
            false => taken.map(|t| t.0),
        };
        match what {
            Turn::Progress if taken.is_some() => taken.map_or(Value::None, |t| t.1.into()),
            Turn::Progress if live.sounding(row) == Some(j) => {
                live.part(row).map_or(Value::None, Value::from)
            }
            Turn::Progress => Value::None,
            Turn::Round => number(count().map(|c| c.round)),
            Turn::Rounds => number(count().and_then(|c| c.of)),
            Turn::Wait => live.until(i, j).map_or(Value::None, |quarters| {
                let unit = self.a.now.session.section(self.a.cursor).unit();
                (quarters / unit).into()
            }),
            Turn::Way => live.how(i, j).map_or(Value::None, |h| if h.second { 2 } else { 1 }.into()),
            Turn::Release => {
                let what = live.how(i, j).and_then(|h| h.release);
                what.map_or(Value::None, |r| format!("{r:?}").to_lowercase().into())
            }
            Turn::Gone => live.how(i, j).map_or(Value::None, |h| h.gone.into()),
            Turn::Words => live
                .told(i, j)
                .map_or(Value::None, |[text, _]| text.into()),
        }
    }
    pub(super) fn column_turn(&self, i: usize, what: Turn) -> Value {
        match self.a.live.column(i) {
            Some(j) => self.cell_turn(i, j, what),
            None => Value::None,
        }
    }
    pub(super) fn column_clip(&self, i: usize) -> Value {
        match self.a.live.column(i) {
            Some(j) if i < self.a.now.session.tracks.len() => self.a.slot_name(i, j).into(),
            _ => Value::None,
        }
    }
}
