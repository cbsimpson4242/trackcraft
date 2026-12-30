// SPDX-License-Identifier: GPL-3.0-or-later
//! The notes of the open clip as steps of a grid, for controllers with pads.
//! It is the clip that the note tools are about, and every change is a step to
//! undo, as one in the piano roll is.
use super::*;

/// The part of the clip that is heard, on ticks from where it begins.
#[derive(Clone, Default)]
pub struct Shown {
    /// Notes that begin in there or reach into it, with ticks of the content.
    pub notes: Vec<Note>,
    /// Where it begins on ticks of the content, and how many it has.
    pub from: u32,
    pub ticks: u32,
}
/// A step of the grid: from one tick to another, and a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub from: u32,
    pub to: u32,
    pub key: u8,
}
impl Step {
    /// The note begins in it.
    pub fn begins(&self, n: &Note) -> bool {
        n.key == self.key && (self.from..self.to).contains(&n.tick)
    }
    /// The note began before and still sounds.
    pub fn holds(&self, n: &Note) -> bool {
        n.key == self.key && n.tick < self.from && n.tick + n.len > self.from
    }
}

impl Studio {
    /// The clock of the open clip, with that clip on its content.
    fn steps_clock(&self) -> Option<(Clip, Clock)> {
        let look = self.sheet_place().map_or(Look::New, Look::Clip);
        let clip = self.sheet_clip(look)?;
        let t = self.sheet_track()?;
        let groove = self.now.session.play.groove_of(t, &clip);
        let clock = Clock::new(t, u32::MAX).with(groove, &clip);
        Some((clip, clock))
    }
    /// What the steps are about. None on a track that has no notes.
    pub(in crate::studio) fn steps_shown(&mut self) -> Option<Shown> {
        let seq = self.sheet_notes().ok()?;
        let all = seq.bars * BAR;
        let (from, to) = match (self.sheet_place(), self.steps_clock()) {
            (Some(_), Some((c, clock))) => {
                let tick = |frame| clock.tick(frame).round().clamp(0., all as f64) as u32;
                let end = c.repeat().map_or(all, |r| r.end());
                let from = tick(c.offset);
                (from, tick(c.offset + c.len).min(end).max(from))
            }
            _ => (0, all),
        };
        let mut notes = seq.notes;
        notes.retain(|n| n.tick < to && n.tick + n.len > from);
        Some(Shown {
            notes,
            from,
            ticks: to - from,
        })
    }
    /// Where the playhead is in the clip, on ticks of its content.
    pub(in crate::studio) fn steps_playhead(&self) -> Option<f64> {
        let place = self.sheet_place()?;
        let (c, clock) = self.steps_clock()?;
        let here = matches!(place, Place::Clip(_)) && (c.start..c.end()).contains(&self.cursor);
        self.play.as_ref().filter(|_| here)?;
        let tick = clock.tick(c.offset + self.cursor - c.start);
        Some(match c.repeat() {
            Some(r) if tick >= r.end() as f64 => {
                r.from as f64 + (tick - r.from as f64) % r.len as f64
            }
            _ => tick,
        })
    }
    /// Other notes for the open clip, or for a new one at the playhead.
    pub(in crate::studio) fn steps_change(
        &mut self,
        label: &str,
        edit: impl FnOnce(&mut Vec<Note>),
    ) -> Result<()> {
        ensure!(!self.holding(), "Let go of the pointer first");
        self.editable()?;
        self.release()?;
        self.finish_write();
        self.roll_sync();
        let mut seq = self.sheet_notes()?;
        let old = seq.notes.clone();
        edit(&mut seq.notes);
        seq.tidy();
        if seq.notes == old {
            return Ok(());
        }
        ensure!(seq.notes.len() <= MAX_NOTES, "This sequence is full");
        let new = fresh(&old, &seq.notes);
        self.midi.last = None;
        self.sheet_set(label, seq, &new)?;
        self.roll_sync();
        Ok(())
    }
    /// Put a note on a step, or give the one there this velocity. One that
    /// sounds on until there ends there.
    pub(in crate::studio) fn step_put(&mut self, step: Step, velocity: f64) -> Result<()> {
        let velocity = (velocity * 127.).round().clamp(1., 127.) as u8;
        self.steps_change("Step", |notes| {
            let mut found = false;
            for n in notes.iter_mut().filter(|n| step.begins(n)) {
                (n.velocity, found) = (velocity, true);
            }
            if found {
                return;
            }
            for n in notes.iter_mut().filter(|n| step.holds(n)) {
                let len = step.from - n.tick;
                n.expression = n.expression.part(0., len as f64 / n.len as f64);
                n.len = len;
            }
            notes.push(Note {
                tick: step.from,
                key: step.key,
                len: (step.to - step.from).max(1),
                velocity,
                expression: Default::default(),
                ops: Default::default(),
            });
        })
    }
    /// Take away every note that begins on a step.
    pub(in crate::studio) fn step_clear(&mut self, step: Step) -> Result<()> {
        self.steps_change("Clear step", |notes| notes.retain(|n| !step.begins(n)))
    }
    /// How long the note on a step lasts, up to the end of the clip.
    pub(in crate::studio) fn step_last(&mut self, step: Step, ticks: u32, end: u32) -> Result<()> {
        self.steps_change("Length of step", |notes| {
            for n in notes.iter_mut().filter(|n| step.begins(n)) {
                n.len = ticks.min(end.saturating_sub(n.tick)).max(1);
            }
        })
    }
}
