// SPDX-License-Identifier: GPL-3.0-or-later
//! What is done with marked time and has no older command: repeating it so many
//! times, and turning it around.
use super::*;
use crate::audio::automation::Owner;
use arrange::{count, On};
use session::ranges::{curves::Time, time::MOST_ROUNDS};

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
        if self.lanes_only() {
            return self.strand_refusal(strands::Key::Delete);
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
        if self.lanes_only() {
            return self.strand_refusal(strands::Key::Reverse);
        }
        let range = self.arrange.range?;
        let lanes = self.arrange.lanes.as_ref();
        let on = |i| lanes.is_none_or(|l| l.contains(&i));
        let clips = !self.clips_within(range, on).is_empty();
        let s = &self.now.session;
        let turns = |i: usize| {
            let owner = Owner::Track(i);
            s.goes_along(owner) && s.drawn(owner).iter().any(|p| s.follows(owner, p))
        };
        let along = (0..s.tracks.len()).any(|i| on(i) && turns(i));
        let some = clips || along || !self.curves_around().is_empty();
        (!some).then_some("Nothing in the marked time")
    }
    /// Whether a command does something with the marked time now.
    pub fn marked_ready(&self, command: &str) -> bool {
        let here = [commands::Context::Arrange, commands::Context::Global];
        self.blocked_in(commands::index(command), &here).is_none()
    }
    fn marked_time(&self) -> Result<Marked> {
        if let Some(why) = self.marked_refusal() {
            bail!(why);
        }
        let range = self.arrange.range.context("Mark some time first")?;
        Ok((range, self.arrange.lanes.clone()))
    }
    /// Ask how often the marked time comes again.
    pub(in crate::studio) fn marked_ask(&mut self) -> Result<()> {
        if !self.lanes_only() {
            self.marked_time()?;
        }
        self.enter(
            entry::What::Rounds,
            "Repeat marked time",
            USUAL.to_string(),
            "How many times it comes again. What follows moves back",
        );
        Ok(())
    }
    pub(in crate::studio) fn marked_repeat(&mut self, text: &str) -> Result<()> {
        let times: u32 = text.trim().parse().ok().context("Type a whole number")?;
        let label = told!("Repeat time {count}", count = count(times as usize, "time"));
        if self.lanes_only() {
            return self.marked_again(&label, times);
        }
        let ((a, b), lanes) = self.marked_time()?;
        let beside = self.curves_apart();
        self.arrange_change(&label, |s| {
            s.repeat_range((a, b), times, lanes.as_deref())?;
            s.time_curves((a, b), Time::Again(times), &beside)
        })?;
        self.arrange.on = On::Time;
        self.arrange.range = Some((a, b));
        self.status = said!("{label}   •   Ctrl+Z to undo", label);
        Ok(())
    }
    /// The same where only lanes are marked.
    fn marked_again(&mut self, label: &str, times: u32) -> Result<()> {
        ensure!(
            (1..=MOST_ROUNDS).contains(&times),
            "Repeat it from once to {MOST_ROUNDS} times",
            MOST_ROUNDS);
        let mark = self.arrange.strands.mark;
        let (a, b) = mark.context("Mark some time first")?;
        let room = MAX_FRAMES.saturating_sub(self.now.session.end().max(b));
        ensure!(
            room / (b - a).max(1) >= times.into(),
            "Timeline limit reached"
        );
        self.lane_time(label, Time::Again(times))?;
        self.arrange.strands.mark = mark;
        Ok(())
    }
    /// Play it backwards, clips and what is in them. Sound is turned away from
    /// the window.
    pub(in crate::studio) fn marked_turn(&mut self) -> Result<()> {
        if self.lanes_only() {
            return self.lane_time("Reverse time in lanes", Time::Reverse);
        }
        let (range, lanes) = self.marked_time()?;
        let beside = self.curves_around();
        // Every clip that is being turned around says so.
        let on = |i: usize| lanes.as_ref().is_none_or(|l| l.contains(&i));
        let tracks = &self.now.session.tracks;
        let over = self.clips_within(range, on).into_iter();
        let over = over.filter(|(i, j)| tracks[*i].sound_at(*j));
        let over = over.map(|(i, j)| (i, tracks[i].lane.clips[j].clone())).collect();
        self.stretch_about(over);
        self.wave_submit(clip::Task {
            work: Box::new(move |s, progress| {
                let done = s.turned_marked(range, lanes.as_deref(), &beside, progress)?;
                Ok(Box::new(move |r: &mut Revision| {
                    r.session.place_turned(done)
                }))
            }),
            doing: "Reversing",
            done: say("Marked time runs backwards   •   Ctrl+Z to undo").into(),
            shown: None,
            tempo: None,
        })
    }
}
