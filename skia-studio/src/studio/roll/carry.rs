// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves that notes carry for settings of their track, as one edit of the
//! roll. Their editor is in `studio/carried.rs`.
use super::*;

impl Roll {
    /// Change what some notes carry. None if they carry that already.
    pub fn carry(
        &self,
        who: &[usize],
        change: &crate::session::carried::Change,
        label: String,
    ) -> Result<Option<Edit>> {
        let mut notes = self.notes.clone();
        for i in who {
            let n = notes.get_mut(*i).context("Select notes first")?;
            n.expression.carry = change.on(n.expression.carry)?;
        }
        Ok((notes != self.notes).then(|| Edit {
            notes,
            picked: self.picked.clone(),
            bars: self.ticks / BAR,
            cursor: self.cursor,
            label,
        }))
    }
    /// Choose the note at a tick, as a click below it does.
    pub fn choose_at(&mut self, tick: f64) {
        let here = |n: &Note| (f64::from(n.tick)..f64::from(n.tick + n.len)).contains(&tick);
        if let Some(i) = self.notes.iter().position(here) {
            self.only(i);
        }
    }
    /// Choose this many notes from the first one on.
    #[cfg(test)]
    pub fn choose_first(&mut self, count: usize) {
        self.picked.iter_mut().enumerate().for_each(|(i, p)| *p = i < count);
    }
}
