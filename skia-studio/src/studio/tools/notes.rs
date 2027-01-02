// SPDX-License-Identifier: GPL-3.0-or-later
//! The time tool of the piano roll, and the second ways of its knife and its
//! eraser: a cut at every grid line, and only a part of the notes.
use super::*;

/// What holds notes beside the grid.
#[derive(Clone, Debug, Default)]
pub struct Hold {
    /// Both ends of notes that lie still.
    pub edges: bool,
    /// The markers, on ticks of the clip, and the playhead.
    pub on: bool,
    pub marks: Vec<f64>,
    /// Ticks in reach of the pointer.
    pub reach: f64,
}

impl Roll {
    /// A line of the grid, or something closer that holds.
    pub(in crate::studio::roll) fn held(&self, tick: f64, line: i64) -> i64 {
        let edges = self.hold.edges || self.tools.tool == Tool::Time;
        let mut best = ((line as f64 - tick).abs(), line);
        let mut see = |at: f64| {
            let far = (at - tick).abs();
            if far <= self.hold.reach && far < best.0 {
                best = (far, at.round() as i64);
            }
        };
        if self.hold.on {
            self.hold
                .marks
                .iter()
                .copied()
                .chain(self.playhead)
                .for_each(&mut see);
        }
        if edges {
            let from = tick - self.hold.reach;
            let end = self
                .notes
                .partition_point(|n| n.tick as f64 <= tick + self.hold.reach);
            // What moves now is not what it moves to.
            for (n, on) in self.notes[..end].iter().zip(&self.picked) {
                if !on && (n.tick + n.len) as f64 >= from {
                    see(n.tick as f64);
                    see((n.tick + n.len) as f64);
                }
            }
        }
        best.1
    }
    /// Notes, and the ticks and rows of a drag over them, both ends included.
    fn over(&self, from: (f64, f32), to: (f64, f32)) -> (Vec<usize>, (u32, u32)) {
        let last = self.ticks as f64;
        let (a, b) = (from.0.min(to.0), from.0.max(to.0));
        let line = |t: f64| self.near(t.clamp(0., last)).clamp(0, last as i64) as u32;
        let (a, b) = (line(a), line(b));
        let (low, high) = (from.1.min(to.1).floor(), from.1.max(to.1).floor());
        let within = |i: &usize| {
            let n = &self.notes[*i];
            let row = self.rows.row(n.key.into()) as f32;
            (low..=high).contains(&row) && n.tick < b.max(a + 1) && n.tick + n.len > a
        };
        ((0..self.notes.len()).filter(within).collect(), (a, b))
    }
    /// Time that a drag of the time tool marks, on the grid.
    pub(super) fn marks(&self, from: f64, to: f64) -> (u32, u32) {
        let last = self.ticks as f64;
        let line = |t: f64| self.near(t.clamp(0., last)).clamp(0, last as i64) as u32;
        (line(from.min(to)), line(from.max(to)))
    }
    /// The time that the drag under way marks, if it marks any.
    pub fn marked(&self) -> Option<(u32, u32)> {
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Tool(Drag::Time { from, to })) => Some(self.marks(*from, *to)),
            _ => None,
        }
    }
    /// Notes that the knife under way cuts at grid lines, and where.
    pub fn slicing(&self) -> Option<Vec<(usize, Vec<u32>)>> {
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Tool(Drag::Slice { from, to })) => Some(self.slices(*from, *to)),
            _ => None,
        }
    }
    /// Notes that the eraser under way takes a part of, and the time of it.
    pub fn rubbing(&self) -> Option<(Vec<usize>, (u32, u32))> {
        match self.held.as_ref().map(|h| &h.gesture) {
            Some(Gesture::Tool(Drag::Rub { from, to })) => Some(self.rubs(*from, *to)),
            _ => None,
        }
    }
    /// Select every note that sounds between two ticks.
    pub(super) fn pick_time(&mut self, (a, b): (u32, u32)) {
        for (n, on) in self.notes.iter().zip(&mut self.picked) {
            *on = n.tick < b && n.tick + n.len > a;
        }
        self.anchor = None;
    }
    /// Select these notes and no others.
    pub(in crate::studio) fn pick_set(&mut self, picked: Vec<bool>) {
        self.picked = picked;
        self.picked.resize(self.notes.len(), false);
        self.anchor = None;
    }
    /// Time marked with the keys: from the first selected note to the note
    /// cursor, or a step at the cursor. All of the sequence, if asked to.
    pub fn mark_here(&mut self, all: bool) -> (u32, u32) {
        let (at, step) = (self.cursor.0, self.step());
        let first = self.first().map(|i| self.notes[i].tick);
        let end = self.meters.after(at, step).min(self.ticks);
        let range = match first {
            _ if all => (0, self.ticks),
            Some(first) if first < at => (first, end),
            _ => (at, end),
        };
        self.pick_time(range);
        range
    }
    /// Notes cut at every grid line that they lie over between two ticks.
    pub(super) fn slices(&self, from: (f64, f32), to: (f64, f32)) -> Vec<(usize, Vec<u32>)> {
        let (all, range) = self.over(from, to);
        let whole = range.0 == range.1;
        let lines = |i: usize| {
            let n = &self.notes[i];
            let (a, b) = match whole {
                true => (n.tick, n.tick + n.len),
                false => (range.0.max(n.tick), range.1.min(n.tick + n.len)),
            };
            let mut at = a;
            let mut out = vec![];
            if at > n.tick && self.meters.floor(at, self.step()) == at {
                out.push(at);
            }
            loop {
                at = self.meters.after(at, self.step());
                if at > b || at >= n.tick + n.len {
                    break out;
                }
                out.push(at);
            }
        };
        let cuts = all.into_iter().map(|i| (i, lines(i)));
        cuts.filter(|c| !c.1.is_empty()).collect()
    }
    pub(super) fn sliced(&self, cuts: &[(usize, Vec<u32>)]) -> Result<Edit> {
        let gone: Vec<usize> = cuts.iter().map(|c| c.0).collect();
        let mut new = vec![];
        for (i, at) in cuts {
            let mut rest = self.notes[*i];
            for t in at {
                let [a, b] = cut(&rest, *t, self.bpm);
                new.push(a);
                rest = b;
            }
            new.push(rest);
        }
        let label = told!("Split {plural} at grid lines", plural = plural(cuts.len()));
        self.replaced(&gone, new, label)
    }
    /// What the eraser takes where only a part goes: the notes, and the time.
    pub(super) fn rubs(&self, from: (f64, f32), to: (f64, f32)) -> (Vec<usize>, (u32, u32)) {
        let (all, (a, b)) = self.over(from, to);
        if a < b {
            return (all, (a, b));
        }
        // A click takes a step of the grid.
        let at = (from.0.max(0.) as u32).min(self.ticks - 1);
        let (a, b) = (
            self.meters.floor(at, self.step()),
            self.meters.after(at, self.step()),
        );
        let in_step = |i: &usize| {
            let n = &self.notes[*i];
            n.tick < b && n.tick + n.len > a && self.rows.row(n.key.into()) as f32 == from.1.floor()
        };
        ((0..self.notes.len()).filter(in_step).collect(), (a, b))
    }
    pub(super) fn rubbed(&self, all: &[usize], (a, b): (u32, u32)) -> Result<Edit> {
        ensure!(!all.is_empty(), "Nothing to erase here");
        let mut new = vec![];
        for i in all {
            let n = self.notes[*i];
            let end = n.tick + n.len;
            let rest = match n.tick < a {
                true => {
                    let [left, rest] = cut(&n, a, self.bpm);
                    new.push(left);
                    rest
                }
                false => n,
            };
            if end > b {
                new.push(cut(&rest, b, self.bpm)[1]);
            }
        }
        let mut edit = self.replaced(all, new, told!("Erased part of {plural}", plural = plural(all.len())))?;
        edit.picked.fill(false);
        Ok(edit)
    }
    /// A tool at the note cursor.
    pub fn use_tool(
        &mut self,
        hand: (Tool, bool),
        second: bool,
        area: Area,
    ) -> Result<Option<Edit>> {
        let row = self.rows.row(self.cursor.1.into()) as f32 + 0.5;
        let spot = (self.cursor.0 as f64, row);
        // The pencil's second way is the eraser.
        let (tool, second) = match hand {
            (Tool::Plain, true) if second => (Tool::Eraser, false),
            (Tool::Plain, true) => return self.key(Key::Insert, area),
            (tool, _) => (tool, second),
        };
        let note = self.beneath().context("No note at the note cursor");
        match tool {
            Tool::Eraser if second => {
                let (all, range) = self.rubs(spot, spot);
                self.rubbed(&all, range).map(Some)
            }
            Tool::Eraser => {
                let i = note?;
                let kept = (0..self.notes.len()).filter(|k| *k != i);
                let kept = kept.map(|k| (self.notes[k], self.picked[k])).collect();
                Ok(Some(self.edit(kept, "Erased 1 note")))
            }
            Tool::Knife if second => {
                let i = note?;
                let whole = self.slices(spot, spot).into_iter().filter(|c| c.0 == i);
                let whole: Vec<_> = whole.collect();
                ensure!(!whole.is_empty(), "No grid line lies inside this note");
                self.sliced(&whole).map(Some)
            }
            Tool::Knife => {
                let cuts = self.crossings(spot, spot);
                ensure!(
                    !cuts.is_empty(),
                    "Put the note cursor inside a note to split it"
                );
                self.split(&cuts).map(Some)
            }
            _ => {
                let i = note?;
                match second {
                    true => self.picked[i] = !self.picked[i],
                    false => self.only(i),
                }
                Ok(None)
            }
        }
    }
}
