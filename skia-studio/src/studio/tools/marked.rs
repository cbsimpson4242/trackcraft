// SPDX-License-Identifier: GPL-3.0-or-later
//! What is done with marked time and has no older command: repeating it so many
//! times, and turning it around.
use super::*;
use arrange::{count, On};

/// Rounds that are suggested.
const USUAL: u32 = 3;

/// Marked time and its tracks, or everything.
type Marked = ((u64, u64), Option<Vec<usize>>);

impl Studio {
    /// Why nothing can be done with marked time now.
    pub(in crate::studio) fn marked_refusal(&self) -> Option<&'static str> {
        if self.live.running {
            return Some(commands::LIVE);
        }
        if self.capturing() {
            return Some(commands::TAKING);
        }
        let marked = self.arrange.on == On::Time && self.arrange.range.is_some();
        (!marked).then_some("Mark some time first")
    }
    /// The same for turning it around, which needs something in there.
    pub(in crate::studio) fn marked_turn_refusal(&self) -> Option<&'static str> {
        let refusal = self.marked_refusal();
        if refusal.is_some() {
            return refusal;
        }
        let range = self.arrange.range?;
        let lanes = self.arrange.lanes.as_ref();
        let on = |i| lanes.is_none_or(|l| l.contains(&i));
        let none = self.clips_within(range, on).is_empty();
        none.then_some("Nothing in the marked time")
    }
    /// Whether a command does something with the marked time now.
    pub fn marked_ready(&self, command: &str) -> bool {
        let here = [commands::Context::Arrange, commands::Context::Global];
        self.blocked_in(commands::index(command), &here).is_none()
    }
    fn marked_time(&self) -> Result<Marked> {
        if let Some(why) = self.marked_refusal() {
            anyhow::bail!(why);
        }
        let range = self.arrange.range.context("Mark some time first")?;
        Ok((range, self.arrange.lanes.clone()))
    }
    /// Ask how often the marked time comes again.
    pub(in crate::studio) fn marked_ask(&mut self) -> Result<()> {
        self.marked_time()?;
        self.enter(
            entry::What::Rounds,
            "Repeat marked time",
            USUAL.to_string(),
            "How many times it comes again. What follows moves back",
        );
        Ok(())
    }
    pub(in crate::studio) fn marked_repeat(&mut self, text: &str) -> Result<()> {
        let ((a, b), lanes) = self.marked_time()?;
        let times: u32 = text.trim().parse().ok().context("Type a whole number")?;
        let label = format!("Repeat time {}", count(times as usize, "time"));
        self.arrange_change(&label, |s| s.repeat_range((a, b), times, lanes.as_deref()))?;
        self.arrange.on = On::Time;
        self.arrange.range = Some((a, b));
        self.status = format!("{label}   •   Ctrl+Z to undo");
        Ok(())
    }
    /// Play it backwards, clips and what is in them. Sound is turned away from
    /// the window.
    pub(in crate::studio) fn marked_turn(&mut self) -> Result<()> {
        let (range, lanes) = self.marked_time()?;
        self.wave_submit(clip::Task {
            work: Box::new(move |s, progress| {
                let done = s.turned_range(range, lanes.as_deref(), progress)?;
                Ok(Box::new(move |r: &mut Revision| {
                    r.session.place_turned(done)
                }))
            }),
            doing: "Reversing",
            done: "Marked time runs backwards   •   Ctrl+Z to undo".into(),
            shown: None,
            tempo: None,
        })
    }
}
